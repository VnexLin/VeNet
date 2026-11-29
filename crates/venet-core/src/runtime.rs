//! Shared start-up path for console and service mode.

use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::Context as _;
use tokio::net::TcpListener;
use venet_common::control::{ControlError, ControlInfo};
use venet_common::{DEFAULT_CONTROL_LISTEN, paths};

use tokio::sync::watch;
use venet_common::api::StatsSnapshot;

use crate::adapters::AdapterManager;
use crate::conntrack::ConnTable;
use crate::dns::Resolver;
use crate::outbound::OutboundSet;
use crate::proxy::{ProxyController, ProxyCtx};
use crate::takeover::Takeover;
use crate::{api, logging};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Console,
    Service,
}

impl Mode {
    pub fn as_str(self) -> &'static str {
        match self {
            Mode::Console => "console",
            Mode::Service => "service",
        }
    }
}

/// State shared by all API handlers.
pub struct AppState {
    pub started: Instant,
    pub mode: Mode,
    pub control: ControlInfo,
    pub elevated: bool,
    pub adapters: Arc<AdapterManager>,
    pub outbounds: Arc<OutboundSet>,
    pub conns: Arc<ConnTable>,
    pub takeover: Takeover,
    /// Bundled mihomo ("内置内核").
    pub kernel: Arc<crate::kernel::Kernel>,
    /// VeNet's own virtual adapter (Wintun).
    pub vnic: Arc<crate::vnic::Vnic>,
    pub stats: watch::Receiver<StatsSnapshot>,
    /// Becomes true when the core is shutting down (WebSocket sessions end on it).
    pub shutdown: watch::Receiver<bool>,
    /// Graceful stop requested over the API (console mode only).
    pub stop: Arc<tokio::sync::Notify>,
}

impl AppState {
    /// Re-scans adapters and rebuilds the exit list (blocking Win32 work).
    pub fn refresh_outbounds_blocking(&self) -> anyhow::Result<()> {
        let adapters = self.adapters.reconcile()?;
        self.outbounds
            .update(&self.adapters.bound(&adapters), &adapters);
        Ok(())
    }
}

const RECONCILE_INTERVAL: Duration = Duration::from_secs(3);
const TAKEOVER_INTERVAL: Duration = Duration::from_secs(10);
/// Reachability probe of every exit (one TCP handshake per exit).
const HEALTH_INTERVAL: Duration = Duration::from_secs(15);
/// Upper bound for draining HTTP connections on shutdown.
const SHUTDOWN_GRACE: Duration = Duration::from_secs(5);

/// 32 random bytes as 64 lowercase hex chars.
pub fn generate_token() -> anyhow::Result<String> {
    let mut buf = [0u8; 32];
    getrandom::fill(&mut buf).map_err(|e| anyhow::anyhow!("生成随机令牌失败：{e}"))?;
    Ok(buf.iter().map(|b| format!("{b:02x}")).collect())
}

/// Loads `control.json`, creating it when missing. `install` creates it with a
/// private ACL; this fallback is for console runs against a development data dir.
pub fn load_or_create_control() -> anyhow::Result<ControlInfo> {
    let path = paths::control_file();
    match ControlInfo::load(&path) {
        Ok(info) => Ok(info),
        Err(ControlError::NotFound(_)) => {
            std::fs::create_dir_all(paths::data_dir())
                .with_context(|| format!("创建数据目录 {} 失败", paths::data_dir().display()))?;
            let info = ControlInfo {
                listen: DEFAULT_CONTROL_LISTEN.to_string(),
                token: generate_token()?,
            };
            info.save(&path)
                .with_context(|| format!("写入 {} 失败", path.display()))?;
            tracing::info!(path = %path.display(), "已生成控制文件");
            Ok(info)
        }
        Err(e) => Err(e).with_context(|| format!("读取 {} 失败", path.display())),
    }
}

/// Binds the control API and serves until `shutdown` resolves.
pub async fn serve(
    mode: Mode,
    shutdown: impl std::future::Future<Output = ()> + Send + 'static,
) -> anyhow::Result<()> {
    let control = load_or_create_control()?;
    let listener = TcpListener::bind(&control.listen)
        .await
        .with_context(|| format!("控制接口无法监听 {}（端口可能被占用）", control.listen))?;
    let adapters = Arc::new(AdapterManager::load()?);
    let outbounds = Arc::new(OutboundSet::new());
    let conns = Arc::new(ConnTable::new());
    let entry = Arc::new(ProxyController::new(Arc::new(ProxyCtx {
        outbounds: outbounds.clone(),
        resolver: Resolver::new(),
        conns: conns.clone(),
    })));
    let kernel = Arc::new(crate::kernel::Kernel::new());
    let (stats_tx, stats_rx) = watch::channel(StatsSnapshot::default());
    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let state = Arc::new(AppState {
        started: Instant::now(),
        mode,
        control,
        elevated: venet_common::security::is_elevated(),
        adapters: adapters.clone(),
        outbounds: outbounds.clone(),
        conns,
        takeover: Takeover::new(adapters.clone(), entry, kernel.clone()),
        kernel,
        vnic: Arc::new(crate::vnic::Vnic::new(venet_common::security::is_elevated())),
        stats: stats_rx,
        shutdown: shutdown_rx,
        stop: Arc::new(tokio::sync::Notify::new()),
    });

    // Initial exit list before the proxy accepts connections.
    {
        let st = state.clone();
        if let Ok(Err(e)) =
            tokio::task::spawn_blocking(move || st.refresh_outbounds_blocking()).await
        {
            tracing::warn!("初次扫描网卡失败：{e:#}");
        }
    }
    // Re-create VeNet's virtual adapter (it only exists while the core runs).
    if state.adapters.config().vnic_installed {
        let v = state.vnic.clone();
        match tokio::task::spawn_blocking(move || v.ensure()).await {
            Ok(Err(e)) => tracing::warn!("创建虚拟网卡失败：{e:#}"),
            Err(e) => tracing::warn!("创建虚拟网卡任务异常：{e}"),
            Ok(Ok(())) => {}
        }
    }
    let initial = state.takeover.apply().await;
    tracing::info!(
        "接管网络：{}",
        if initial.enabled { "开启" } else { "关闭" }
    );

    // Keep the takeover state applied (Clash reloads reset select groups).
    {
        let st = state.clone();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(TAKEOVER_INTERVAL);
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            tick.tick().await;
            loop {
                tick.tick().await;
                st.takeover.apply().await;
            }
        });
    }

    // Re-identify re-plugged adapters, keep metrics applied, retry pending
    // restores and rebuild the exit list. Polling for now; NotifyIpInterfaceChange arrives in M2.
    {
        let st = state.clone();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(RECONCILE_INTERVAL);
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                tick.tick().await;
                let s = st.clone();
                match tokio::task::spawn_blocking(move || s.refresh_outbounds_blocking()).await {
                    Ok(Err(e)) => tracing::debug!("网卡巡检失败：{e:#}"),
                    Err(e) => tracing::warn!("网卡巡检任务异常：{e}"),
                    Ok(Ok(())) => {}
                }
            }
        });
    }

    // Built-in kernel: refresh subscriptions whose update interval has passed.
    {
        let st = state.clone();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_secs(30 * 60));
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                tick.tick().await;
                let m = st.adapters.clone();
                let changed = tokio::task::spawn_blocking(move || {
                    let mut changed = false;
                    for id in crate::subs::due(&m) {
                        match crate::subs::update(&m, &id) {
                            Ok(_) => changed = true,
                            Err(e) => tracing::warn!("自动更新订阅失败：{e:#}"),
                        }
                    }
                    changed
                })
                .await
                .unwrap_or(false);
                if changed {
                    st.takeover.apply().await;
                }
            }
        });
    }

    // Probe every exit periodically, and at once when the exit list changes.
    {
        let ob = outbounds.clone();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(HEALTH_INTERVAL);
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                tokio::select! {
                    _ = tick.tick() => {}
                    _ = ob.changed() => {}
                }
                ob.probe_all().await;
            }
        });
    }

    // Traffic rates once per second.
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(1));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tick.tick().await;
            if stats_tx.send(outbounds.sample()).is_err() {
                return;
            }
        }
    });
    tracing::info!(
        version = venet_common::VERSION,
        mode = mode.as_str(),
        listen = %state.control.listen,
        elevated = state.elevated,
        data_dir = %paths::data_dir().display(),
        "VeNet 内核已启动"
    );
    let app = api::router(state.clone());
    let (fired_tx, mut fired_rx) = watch::channel(false);
    let stop = state.stop.clone();
    let server = axum::serve(listener, app).with_graceful_shutdown(async move {
        tokio::select! {
            _ = shutdown => {}
            _ = stop.notified() => tracing::info!("收到停止请求"),
        }
        let _ = fired_tx.send(true);
        // Ends WebSocket sessions so graceful shutdown can finish.
        let _ = shutdown_tx.send(true);
    });
    let server = tokio::spawn(async move { server.await });
    let _ = fired_rx.wait_for(|v| *v).await;
    // Give Clash its DIRECT path back before anything else stops.
    state.takeover.release().await;
    state.vnic.close();
    match tokio::time::timeout(SHUTDOWN_GRACE, server).await {
        Ok(Ok(Err(e))) => return Err(anyhow::Error::from(e).context("控制接口异常退出")),
        Err(_) => tracing::warn!("部分控制连接未能及时关闭，强制退出"),
        _ => {}
    }
    tracing::info!("VeNet 内核已停止");
    Ok(())
}

/// `venet-core run`
pub fn run_console() -> anyhow::Result<()> {
    logging::init_console();
    if !venet_common::security::is_elevated() {
        tracing::warn!("当前不是管理员权限：修改跃点数等需要提权的功能将不可用");
    }
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    rt.block_on(serve(Mode::Console, async {
        let _ = tokio::signal::ctrl_c().await;
        tracing::info!("收到 Ctrl+C，正在停止");
    }))
}
