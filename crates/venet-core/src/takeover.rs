//! "接管网络" switch: gets traffic into VeNet's mixed port (127.0.0.1:<port>).
//!
//! Modes (config `mode`, chosen next to the switch):
//! - `system`: VeNet takes over by itself. For now the logged-in user's
//!   Windows system proxy is pointed at VeNet (original settings saved and
//!   restored byte-exactly); VeNet's own TUN comes later.
//! - `clash_verge`: Clash Verge Rev is the upstream TUN. VeNet injects its
//!   forwarding block into Clash Verge's global extension script, and flips
//!   the `VeNet` select group through Clash's controller (named pipe), so
//!   the traffic Clash would send DIRECT is handed to VeNet.
//! - `clash_mi`: same linkage through Clash Mi's controller; the script is
//!   applied by the user (no automatic injection yet).
//!
//! Off: the group goes back to DIRECT, the system proxy is restored, the
//! entry stops; the service keeps running for management. The injected
//! block stays while the mode is `clash_verge` (harmless: the group is on
//! DIRECT) and is removed when another mode is chosen or the service is
//! deleted.
//!
//! The state lives in config.json and is re-applied every few seconds (Clash
//! reloads reset select groups). On service shutdown everything is released
//! and the next start resumes from config. If the core dies without that,
//! Clash's `VeNet-Auto` fallback group falls back to DIRECT on its own, and
//! the system proxy backup in config.json is restored on next start or on
//! uninstall.

use std::sync::Arc;

use serde::Serialize;
use venet_common::errcode;

use crate::adapters::AdapterManager;
use crate::clash_script::{self, ScriptParams, VergeState};
use crate::config::{ClashConfig, CoreConfig, TakeoverMode};
use crate::conntrack::now_ms;
use crate::mihomo::{self, ClashProbe};
use crate::netif::{classify, discover};
use crate::proxy::{EntryStatus, ProxyController};
use crate::sysproxy;

pub const DIRECT: &str = "DIRECT";

#[derive(Debug, Clone, Serialize, Default)]
pub struct ClashState {
    /// Clash's controller answered.
    pub connected: bool,
    pub endpoint: Option<String>,
    pub version: Option<String>,
    pub group_exists: bool,
    pub current: Option<String>,
    pub error: Option<String>,
    pub checked_ms: u64,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct SysProxyState {
    /// VeNet's proxy is currently set for the user.
    pub active: bool,
    pub server: Option<String>,
    /// Someone else changed the proxy while VeNet's was active; VeNet left it alone.
    pub overridden: bool,
    pub error: Option<String>,
    /// Code for `error` (internal; the takeover problem carries it to the UI).
    #[serde(skip)]
    pub error_code: Option<&'static str>,
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Effective {
    Off,
    /// Clash hands its DIRECT traffic to VeNet.
    Clash,
    /// Windows system proxy points at VeNet.
    SystemProxy,
    /// The bundled mihomo takes over (TUN or system proxy to its port).
    Kernel,
    /// Takeover is on but cannot take effect (see `problem`).
    Blocked,
}

/// Why the takeover is not in effect: a code from `docs/ERRORS.md` plus the
/// message for this occurrence.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Problem {
    pub code: &'static str,
    pub message: String,
}

impl Problem {
    fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ClashSettingsView {
    pub controller: String,
    pub has_secret: bool,
    pub group: String,
    pub target: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct TakeoverStatus {
    pub enabled: bool,
    pub mode: TakeoverMode,
    pub effective: Effective,
    /// Why the takeover is not fully in effect.
    pub problem: Option<Problem>,
    pub port: u16,
    pub entry: EntryStatus,
    pub clash: ClashState,
    pub sysproxy: SysProxyState,
    /// Clash Verge injection state (mode `clash_verge` only).
    pub verge: Option<VergeState>,
    /// Takeover off, built-in mode: mihomo runs for the proxy panel only.
    pub kernel_standby: bool,
    pub clash_settings: ClashSettingsView,
}

/// Conflicts to show before enabling system mode.
#[derive(Debug, Clone, Serialize, Default)]
pub struct Preflight {
    /// Another program's system proxy (server or PAC) currently enabled.
    pub other_proxy: Option<String>,
    /// The system default exit is a virtual adapter (TUN / VPN).
    pub tun_default_route: Option<String>,
    /// A running Clash (mihomo) controller was found.
    pub clash_running: bool,
    pub error: Option<String>,
}

#[derive(Default)]
struct Runtime {
    effective: Option<Effective>,
    problem: Option<Problem>,
    clash: ClashState,
    sysproxy: SysProxyState,
    verge: Option<VergeState>,
    kernel_standby: bool,
}

pub struct Takeover {
    adapters: Arc<AdapterManager>,
    entry: Arc<ProxyController>,
    kernel: Arc<crate::kernel::Kernel>,
    rt: tokio::sync::Mutex<Runtime>,
    /// Serialises apply/release so two ticks never race on Clash, files or the registry.
    gate: tokio::sync::Mutex<()>,
    /// Last enhancement result (rule edits + extension + script), keyed by a
    /// hash of its inputs: the script is not re-run on every tick.
    enhanced: std::sync::Mutex<Option<(u64, Result<String, String>)>>,
}

fn pipes_for(mode: TakeoverMode) -> &'static [&'static str] {
    match mode {
        TakeoverMode::ClashMi => mihomo::CLASH_MI_PIPES,
        _ => mihomo::VERGE_PIPES,
    }
}

async fn probe_clash(
    cfg: &ClashConfig,
    prefixes: &[&str],
) -> (ClashState, Option<mihomo::Client>, Vec<String>) {
    let mut st = ClashState {
        checked_ms: now_ms(),
        ..Default::default()
    };
    let client = match mihomo::Client::new(cfg, prefixes) {
        Ok(c) => c,
        Err(e) => {
            st.error = Some(format!("{e:#}"));
            return (st, None, Vec::new());
        }
    };
    match client.probe().await {
        Ok(ClashProbe {
            endpoint,
            version,
            group_exists,
            group_members,
            current,
        }) => {
            st.connected = true;
            st.endpoint = Some(endpoint);
            st.version = version;
            st.group_exists = group_exists;
            st.current = current;
            (st, Some(client), group_members)
        }
        Err(e) => {
            st.error = Some(format!("{e:#}"));
            (st, None, Vec::new())
        }
    }
}

/// VN-T202 with what the system proxy points at now and a hint for the
/// usual culprits.
fn overridden_problem(sys: &SysProxyState) -> Problem {
    let now = sys.error.as_deref().unwrap_or("");
    let hint = match now.rsplit(':').next() {
        Some("7897") => "，看起来是 Clash Verge 的「系统代理」，请在 Clash Verge 中关闭它",
        Some("7890") => "，看起来是 Clash / mihomo 类软件的系统代理，请在那个软件中关闭",
        Some("10808" | "10809") => "，看起来是 v2rayN 的系统代理，请在 v2rayN 中关闭",
        _ => "",
    };
    let what = if now.is_empty() {
        String::from("系统代理已被其他程序修改")
    } else {
        format!("系统代理已被其他程序改为 {now}{hint}")
    };
    Problem::new(
        errcode::T_SYSPROXY_OVERRIDDEN,
        format!("{what}。处理后关闭再打开“接管网络”即可重新设置"),
    )
}

pub fn script_params(cfg: &CoreConfig, dialer_proxy: bool) -> ScriptParams<'_> {
    ScriptParams {
        port: cfg.proxy.port,
        group: &cfg.clash.group,
        target: &cfg.clash.target,
        dialer_proxy,
    }
}

impl Takeover {
    pub fn new(
        adapters: Arc<AdapterManager>,
        entry: Arc<ProxyController>,
        kernel: Arc<crate::kernel::Kernel>,
    ) -> Self {
        Self {
            adapters,
            entry,
            kernel,
            rt: tokio::sync::Mutex::new(Runtime::default()),
            gate: tokio::sync::Mutex::new(()),
            enhanced: std::sync::Mutex::new(None),
        }
    }

    /// Selects `want` in the group when it differs. Errors go into `st.error`
    /// and are also returned as a problem.
    async fn select(
        client: &mihomo::Client,
        cfg: &ClashConfig,
        members: &[String],
        st: &mut ClashState,
        want: &str,
    ) -> Option<Problem> {
        if !st.group_exists {
            return None;
        }
        let problem = if !members.iter().any(|m| m == want) {
            Problem::new(
                errcode::T_TARGET_MISSING,
                format!("策略组 {} 里没有 {want}，请重新应用联动脚本", cfg.group),
            )
        } else if st.current.as_deref() == Some(want) {
            return None;
        } else {
            match client.select(want).await {
                Ok(()) => {
                    tracing::info!("Clash 策略组 {} 已切换到 {want}", cfg.group);
                    st.current = Some(want.to_string());
                    return None;
                }
                Err(e) => Problem::new(
                    errcode::T_SELECT_FAILED,
                    format!("切换策略组 {} 失败：{e:#}", cfg.group),
                ),
            }
        };
        st.error = Some(problem.message.clone());
        Some(problem)
    }

    /// Hands DIRECT back to every Clash we can reach (both clients' pipes).
    async fn clash_direct_everywhere(cfg: &ClashConfig) -> ClashState {
        let mut first: Option<ClashState> = None;
        for prefixes in [mihomo::VERGE_PIPES, mihomo::CLASH_MI_PIPES] {
            let (mut st, client, members) = probe_clash(cfg, prefixes).await;
            if let Some(c) = &client {
                Self::select(c, cfg, &members, &mut st, DIRECT).await;
            }
            if first.as_ref().is_none_or(|f| !f.connected && st.connected) {
                first = Some(st);
            }
            if !cfg.controller.trim().is_empty() {
                break; // explicit controller: one endpoint only
            }
        }
        first.unwrap_or_default()
    }

    /// Activates VeNet's system proxy (or keeps it), returning its state.
    async fn sysproxy_on(&self, cfg: &CoreConfig, server: String) -> SysProxyState {
        let adapters = self.adapters.clone();
        let backup = cfg.sysproxy_backup.clone();
        tokio::task::spawn_blocking(move || {
            let mut st = SysProxyState {
                server: Some(server.clone()),
                ..Default::default()
            };
            match backup {
                Some(b) if b.applied_server == server => match sysproxy::is_ours(&b) {
                    Ok(true) => st.active = true,
                    // Changed by someone else (e.g. another proxy tool): leave it.
                    Ok(false) => {
                        st.overridden = true;
                        st.error = sysproxy::current_server(&b).ok().flatten();
                    }
                    Err(e) => {
                        st.error = Some(format!("读取系统代理设置失败：{e:#}"));
                        st.error_code = Some(errcode::T_SYSPROXY_FAILED);
                    }
                },
                Some(b) => {
                    // Port changed: rewrite with the new server, keep the original backup.
                    let nb = sysproxy::SysProxyBackup {
                        applied_server: server.clone(),
                        ..b
                    };
                    match sysproxy::reapply(&nb).and_then(|_| {
                        adapters
                            .update_config(|c| c.sysproxy_backup = Some(nb))
                            .map(|_| ())
                    }) {
                        Ok(()) => st.active = true,
                        Err(e) => {
                            st.error = Some(format!("更新系统代理失败：{e:#}"));
                            st.error_code = Some(errcode::T_SYSPROXY_FAILED);
                        }
                    }
                }
                None => match sysproxy::apply(&server) {
                    Ok(b) => {
                        match adapters.update_config(|c| c.sysproxy_backup = Some(b.clone())) {
                            Ok(_) => {
                                tracing::info!("已将系统代理设置为 {server}（原设置已备份）");
                                st.active = true;
                            }
                            Err(e) => {
                                // Without a persisted backup we must not leave our proxy in place.
                                let _ = sysproxy::restore(&b);
                                st.error = Some(format!("保存原代理设置失败，已撤销：{e:#}"));
                                st.error_code = Some(errcode::T_SYSPROXY_BACKUP);
                            }
                        }
                    }
                    Err(e) => {
                        st.error = Some(format!("设置系统代理失败：{e:#}"));
                        st.error_code = Some(errcode::T_SYSPROXY_FAILED);
                    }
                },
            }
            st
        })
        .await
        .unwrap_or_else(|e| SysProxyState {
            error: Some(e.to_string()),
            ..Default::default()
        })
    }

    /// Restores the user's original proxy settings if VeNet's are still in place.
    async fn sysproxy_off(&self) -> SysProxyState {
        let adapters = self.adapters.clone();
        tokio::task::spawn_blocking(move || {
            let mut st = SysProxyState::default();
            let Some(b) = adapters.config().sysproxy_backup else {
                return st;
            };
            match sysproxy::is_ours(&b) {
                Ok(true) => match sysproxy::restore(&b) {
                    Ok(()) => tracing::info!("已恢复原来的系统代理设置"),
                    Err(e) => {
                        st.error = Some(format!("恢复系统代理失败：{e:#}"));
                        st.active = true;
                        return st;
                    }
                },
                Ok(false) => tracing::info!("系统代理已被其他程序修改，保持现状，不再恢复"),
                Err(e) => {
                    st.error = Some(format!("{e:#}"));
                    return st;
                }
            }
            if let Err(e) = adapters.update_config(|c| c.sysproxy_backup = None) {
                st.error = Some(format!("{e:#}"));
            }
            st
        })
        .await
        .unwrap_or_else(|e| SysProxyState {
            error: Some(e.to_string()),
            ..Default::default()
        })
    }

    /// Takeover on in Clash Verge mode: back up the original script (first
    /// time) and make sure the block is injected and up to date.
    async fn verge_on(&self, cfg: &CoreConfig) -> VergeState {
        let adapters = self.adapters.clone();
        let params_cfg = cfg.clone();
        tokio::task::spawn_blocking(move || {
            // A block from a version without backups: take it out first, so the
            // backup below records the user's own script.
            if params_cfg.verge_injected.is_some() {
                let _ = adapters.update_config(|c| {
                    if let Err(e) = clash_script::verge_release(c) {
                        tracing::warn!("移除旧版 Clash Verge 联动失败：{e:#}");
                    }
                });
            }
            let backup = adapters.config().verge_backup;
            let (st, changed) = clash_script::verge_inject(
                &script_params(&params_cfg, false),
                backup.as_ref(),
                |b| {
                    adapters
                        .update_config(|c| c.verge_backup = Some(b.clone()))
                        .map(|_| ())
                },
            );
            if changed {
                tracing::info!("Clash Verge 需要重新加载配置后联动才会生效");
            }
            st
        })
        .await
        .unwrap_or_else(|e| VergeState {
            error: Some(e.to_string()),
            ..Default::default()
        })
    }

    /// Takeover off, other mode, or shutdown: write Clash Verge's original
    /// script back. Returns the state to show (Clash Verge mode only).
    async fn verge_off(&self, cfg: &CoreConfig) -> Option<VergeState> {
        let adapters = self.adapters.clone();
        let show = cfg.mode == TakeoverMode::ClashVerge;
        let pending = cfg.verge_backup.is_some() || cfg.verge_injected.is_some();
        tokio::task::spawn_blocking(move || {
            let mut st = VergeState::default();
            if show && let Ok(p) = clash_script::verge_script_path() {
                st.installed = true;
                st.script_path = Some(p.display().to_string());
            }
            if pending {
                let mut failed = None;
                let saved = adapters.update_config(|c| {
                    if let Err(e) = clash_script::verge_release(c) {
                        failed = Some(e);
                    }
                });
                if let Some(e) = failed.or(saved.err()) {
                    tracing::warn!("还原 Clash Verge 全局扩展脚本失败：{e:#}");
                    st.error = Some(format!("还原 Clash Verge 全局扩展脚本失败：{e:#}"));
                }
            }
            show.then_some(st)
        })
        .await
        .unwrap_or_default()
    }

    /// The config the bundled mihomo should run (generates the controller
    /// secret on first use). `standby`: the takeover is off, so mihomo only
    /// serves the proxy panel: no TUN and loopback only, nothing on the
    /// system changes.
    pub fn kernel_config(&self, cfg: &CoreConfig, standby: bool) -> Result<String, Problem> {
        let mut k = cfg.kernel.clone();
        if k.secret.is_empty() {
            let secret = crate::runtime::generate_token()
                .map_err(|e| Problem::new(errcode::T_KERNEL_START, format!("{e:#}")))?;
            self.adapters
                .update_config(|c| c.kernel.secret = secret.clone())
                .map_err(|e| Problem::new(errcode::T_KERNEL_START, format!("{e:#}")))?;
            k.secret = secret;
        }
        let pipe = crate::kernel::controller_pipe();
        let raw = crate::subs::active_text(k.active.as_deref())
            .map_err(|e| Problem::new(errcode::T_KERNEL_CONFIG, format!("{e:#}")))?;
        let profile = self
            .enhanced_profile(&k, &raw)
            .map_err(|m| Problem::new(errcode::T_KERNEL_CONFIG, m))?;
        crate::profile::build(
            &profile,
            &crate::profile::BuildOptions {
                mixed_port: k.mixed_port,
                allow_lan: k.allow_lan && !standby,
                mode: k.mode,
                tun: k.tun && !standby,
                dns: &k.dns,
                controller_pipe: &pipe,
                secret: &k.secret,
                venet_port: cfg.proxy.port,
                bond_direct: k.bond_direct,
                bond_nodes: k.bond_nodes,
            },
        )
        .map_err(|e| Problem::new(errcode::T_KERNEL_CONFIG, format!("{e:#}")))
    }

    /// Subscription + rule edits + global extension + script (cached).
    fn enhanced_profile(
        &self,
        k: &crate::config::KernelConfig,
        raw: &str,
    ) -> Result<String, String> {
        use std::hash::{Hash, Hasher};
        let entry = k.profiles.iter().find(|p| k.active.as_ref() == Some(&p.id));
        let edits = entry.map(|e| e.rules.clone()).unwrap_or_default();
        let name = entry.map(|e| e.name.clone()).unwrap_or_default();
        let ext = crate::enhance::load_extension().map_err(|e| format!("{e:#}"))?;
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (
            raw,
            &edits.prepend,
            &edits.append,
            &edits.delete,
            &ext.merge,
            &ext.script,
            &name,
        )
            .hash(&mut h);
        let key = h.finish();
        let mut cache = self.enhanced.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((k2, r)) = cache.as_ref()
            && *k2 == key
        {
            return r.clone();
        }
        let r = crate::enhance::enhance(raw, &edits, &ext, &name).map_err(|e| format!("{e:#}"));
        *cache = Some((key, r.clone()));
        r
    }

    /// Takeover off in built-in mode: run mihomo in standby. Returns why it
    /// could not run (shown, but the takeover itself stays off).
    async fn kernel_standby(&self, cfg: &CoreConfig) -> Option<Problem> {
        use crate::kernel::EnsureError;
        let text = match self.kernel_config(cfg, true) {
            Ok(t) => t,
            Err(p) => return Some(p),
        };
        match self.kernel.ensure(&text).await {
            Ok(()) => None,
            Err(EnsureError::NotFound(m)) => Some(Problem::new(errcode::T_KERNEL_MISSING, m)),
            Err(EnsureError::BadConfig(m)) => Some(Problem::new(
                errcode::T_KERNEL_CONFIG,
                format!("mihomo 拒绝了生成的配置：{m}"),
            )),
            Err(EnsureError::Crashed(m)) => Some(Problem::new(errcode::T_KERNEL_CRASH, m)),
            Err(EnsureError::Other(e)) => {
                Some(Problem::new(errcode::T_KERNEL_START, format!("{e:#}")))
            }
        }
    }

    /// Built-in mode: run mihomo, then point the system proxy at it unless
    /// its TUN takes over.
    /// Returns (system proxy state, effective, problem, mihomo runs).
    async fn kernel_on(
        &self,
        cfg: &CoreConfig,
    ) -> (SysProxyState, Effective, Option<Problem>, bool) {
        use crate::kernel::EnsureError;
        let k = &cfg.kernel;
        let failed = |p: Problem| (Effective::Blocked, Some(p));
        let (effective, problem) = if k.tun && !venet_common::security::is_elevated() {
            failed(Problem::new(
                errcode::T_KERNEL_TUN_ADMIN,
                "TUN 需要管理员权限：请安装并使用 VeNet 内核服务，或在内置内核设置里关闭 TUN 改用系统代理",
            ))
        } else {
            match self.kernel_config(cfg, false) {
                Err(p) => failed(p),
                Ok(text) => match self.kernel.ensure(&text).await {
                    Ok(()) => (Effective::Kernel, None),
                    Err(EnsureError::NotFound(m)) => {
                        failed(Problem::new(errcode::T_KERNEL_MISSING, m))
                    }
                    Err(EnsureError::BadConfig(m)) => failed(Problem::new(
                        errcode::T_KERNEL_CONFIG,
                        format!("mihomo 拒绝了生成的配置：{m}"),
                    )),
                    Err(EnsureError::Crashed(m)) => {
                        failed(Problem::new(errcode::T_KERNEL_CRASH, m))
                    }
                    Err(EnsureError::Other(e)) => {
                        failed(Problem::new(errcode::T_KERNEL_START, format!("{e:#}")))
                    }
                },
            }
        };
        let running = effective == Effective::Kernel;
        if !running || k.tun {
            return (self.sysproxy_off().await, effective, problem, running);
        }
        let sys = self
            .sysproxy_on(cfg, format!("127.0.0.1:{}", k.mixed_port))
            .await;
        if sys.active {
            return (sys, Effective::Kernel, None, true);
        }
        let p = if sys.overridden {
            overridden_problem(&sys)
        } else {
            Problem::new(
                sys.error_code.unwrap_or(errcode::T_SYSPROXY_FAILED),
                sys.error
                    .clone()
                    .unwrap_or_else(|| "设置系统代理失败".into()),
            )
        };
        // mihomo keeps running (no restart churn every tick; the panel works).
        (sys, Effective::Blocked, Some(p), true)
    }

    /// Saves the built-in kernel's mode and, when mihomo runs, switches it
    /// live through the controller (no restart, connections stay up).
    pub async fn set_kernel_mode(&self, mode: crate::profile::ProxyMode) -> anyhow::Result<()> {
        let _g = self.gate.lock().await;
        let cfg = self.adapters.update_config(|c| c.kernel.mode = mode)?;
        if self.kernel.running_config().await.is_none() {
            return Ok(());
        }
        let text = self
            .kernel_config(&cfg, !cfg.takeover)
            .map_err(|p| venet_common::errcode::Coded::new(p.code, p.message))?;
        let c = crate::panel::client(&cfg.kernel.secret, true)?;
        crate::panel::set_mode(&c, mode.as_str()).await?;
        self.kernel.adopt(&text).await?;
        tracing::info!("内置内核代理模式已切换为 {}", mode.as_str());
        Ok(())
    }

    /// Makes the running state match config.json.
    pub async fn apply(&self) -> TakeoverStatus {
        let _g = self.gate.lock().await;
        let cfg = self.adapters.config();
        let verge_active = cfg.takeover && cfg.mode == TakeoverMode::ClashVerge;
        let mut verge = None;
        if verge_active {
            verge = Some(self.verge_on(&cfg).await);
        }

        let mut problem = None;
        let mut kernel_wanted = false;
        let mut standby = false;
        let clash;
        let sys;
        let effective;

        if !cfg.takeover {
            clash = Self::clash_direct_everywhere(&cfg.clash).await;
            sys = self.sysproxy_off().await;
            if cfg.mode == TakeoverMode::Builtin && cfg.kernel.active.is_some() {
                // Standby: mihomo runs for the proxy panel (nodes, latency,
                // selection) without taking anything over. VeNet's local entry
                // runs too, so the config matches the active one.
                if let Ok(addr) = cfg.proxy.listen_addr() {
                    self.entry.set(Some(addr)).await;
                }
                problem = self.kernel_standby(&cfg).await;
                kernel_wanted = problem.is_none();
                standby = kernel_wanted;
            } else {
                self.entry.set(None).await;
            }
            effective = Effective::Off;
        } else {
            let entry = match cfg.proxy.listen_addr() {
                Ok(addr) => Ok(self.entry.set(Some(addr)).await),
                Err(e) => Err(Problem::new(
                    errcode::T_ENTRY_ADDR,
                    format!("代理入口端口无效：{e:#}"),
                )),
            };
            let entry_problem = match entry {
                Ok(st) if st.running => None,
                Ok(st) => Some(Problem::new(
                    errcode::T_ENTRY_FAILED,
                    st.error.unwrap_or_else(|| "代理入口未能启动".into()),
                )),
                Err(p) => Some(p),
            };
            if let Some(p) = entry_problem {
                problem = Some(p);
                clash = Self::clash_direct_everywhere(&cfg.clash).await;
                sys = self.sysproxy_off().await;
                effective = Effective::Blocked;
            } else if cfg.mode == TakeoverMode::Builtin {
                // A Clash Verge still linked to VeNet would loop through two cores.
                clash = Self::clash_direct_everywhere(&cfg.clash).await;
                let (s, eff, p, runs) = self.kernel_on(&cfg).await;
                sys = s;
                effective = eff;
                problem = p;
                kernel_wanted = runs;
            } else if cfg.mode == TakeoverMode::System {
                // Make sure no Clash is also routing to VeNet, then set the system proxy.
                clash = Self::clash_direct_everywhere(&cfg.clash).await;
                sys = self
                    .sysproxy_on(&cfg, format!("127.0.0.1:{}", cfg.proxy.port))
                    .await;
                if sys.active {
                    effective = Effective::SystemProxy;
                } else {
                    effective = Effective::Blocked;
                    problem = Some(if sys.overridden {
                        overridden_problem(&sys)
                    } else {
                        Problem::new(
                            sys.error_code.unwrap_or(errcode::T_SYSPROXY_FAILED),
                            sys.error
                                .clone()
                                .unwrap_or_else(|| "设置系统代理失败".into()),
                        )
                    });
                }
            } else {
                sys = self.sysproxy_off().await;
                let app = if cfg.mode == TakeoverMode::ClashVerge {
                    "Clash Verge"
                } else {
                    "Clash Mi"
                };
                let (mut st, client, members) = probe_clash(&cfg.clash, pipes_for(cfg.mode)).await;
                match &client {
                    Some(c) if st.group_exists => {
                        problem =
                            Self::select(c, &cfg.clash, &members, &mut st, &cfg.clash.target).await;
                        effective = if problem.is_none() {
                            Effective::Clash
                        } else {
                            Effective::Blocked
                        };
                    }
                    Some(_) => {
                        effective = Effective::Blocked;
                        problem = Some(match (cfg.mode, &verge) {
                            (TakeoverMode::ClashVerge, Some(v)) if v.injected => Problem::new(
                                errcode::T_VERGE_RELOAD,
                                format!(
                                    "已写入 {app} 全局扩展脚本。请在 {app} 中重新加载配置（或重启 {app}）后生效"
                                ),
                            ),
                            (TakeoverMode::ClashVerge, Some(v)) => Problem::new(
                                errcode::T_VERGE_INJECT,
                                v.error
                                    .clone()
                                    .unwrap_or_else(|| format!("未能写入 {app} 的扩展脚本")),
                            ),
                            _ => Problem::new(
                                errcode::T_GROUP_MISSING,
                                format!(
                                    "{app} 当前配置里没有 {} 策略组，请在设置中复制联动脚本并在 {app} 中启用",
                                    cfg.clash.group
                                ),
                            ),
                        });
                    }
                    None => {
                        effective = Effective::Blocked;
                        let detail = st.error.clone().unwrap_or_default();
                        problem = Some(if !cfg.clash.controller.trim().is_empty() {
                            Problem::new(
                                errcode::T_CONTROLLER_UNREACHABLE,
                                format!(
                                    "无法连接设置中填写的控制接口 {}（{detail}）",
                                    cfg.clash.controller.trim()
                                ),
                            )
                        } else if cfg.mode == TakeoverMode::ClashMi {
                            Problem::new(
                                errcode::T_MI_NOT_FOUND,
                                "没有找到正在运行的 Clash Mi。请确认它已启动，或在设置的 Clash 联动中填写它的控制接口地址",
                            )
                        } else {
                            Problem::new(
                                errcode::T_VERGE_NOT_FOUND,
                                format!("没有找到正在运行的 {app}（{detail}）"),
                            )
                        });
                    }
                }
                clash = st;
            }
        }
        if !verge_active {
            // After Clash is back on DIRECT, give it its original script.
            verge = self.verge_off(&cfg).await;
        }
        if !kernel_wanted {
            self.kernel.stop().await;
        }

        let mut rt = self.rt.lock().await;
        if rt.effective != Some(effective) {
            tracing::info!("接管状态：{effective:?}");
        }
        if let Some(p) = &problem
            && Some(p) != rt.problem.as_ref()
        {
            tracing::warn!("接管网络 [{}]：{}", p.code, p.message);
        }
        *rt = Runtime {
            effective: Some(effective),
            problem,
            clash,
            sysproxy: sys,
            verge,
            kernel_standby: standby,
        };
        drop(rt);
        self.status().await
    }

    /// Service shutdown: give traffic its original path back and Clash Verge
    /// its original script. `takeover` stays as it is in config.json, so the
    /// next start resumes the takeover.
    pub async fn release(&self) {
        let _g = self.gate.lock().await;
        let cfg = self.adapters.config();
        if cfg.takeover {
            Self::clash_direct_everywhere(&cfg.clash).await;
            self.sysproxy_off().await;
        }
        self.verge_off(&cfg).await;
        self.kernel.stop().await;
        self.entry.set(None).await;
    }

    /// Re-checks Clash for the current mode without changing anything.
    pub async fn test_clash(&self) -> ClashState {
        let cfg = self.adapters.config();
        let (mut st, _, _) = probe_clash(&cfg.clash, pipes_for(cfg.mode)).await;
        if st.connected && !st.group_exists {
            st.error = Some(format!(
                "已连接 Clash，但当前配置里没有策略组 {}",
                cfg.clash.group
            ));
        }
        st
    }

    /// Conflict check shown before enabling system mode.
    pub async fn preflight(&self) -> Preflight {
        let cfg = self.adapters.config();
        let ours = format!("127.0.0.1:{}", cfg.proxy.port);
        let mut p = tokio::task::spawn_blocking(move || {
            let mut p = Preflight::default();
            match sysproxy::other_proxy(&ours) {
                Ok(v) => p.other_proxy = v,
                Err(e) => p.error = Some(format!("{e:#}")),
            }
            if let Ok(list) = discover::list()
                && let Some(idx) =
                    discover::best_interface_v4(std::net::Ipv4Addr::new(223, 5, 5, 5))
                && let Some(a) = list.iter().find(|a| a.if_index == idx)
                && classify::kind_of(a) == classify::AdapterKind::Virtual
            {
                p.tun_default_route = Some(format!("{}（{}）", a.name, a.description));
            }
            p
        })
        .await
        .unwrap_or_default();
        p.clash_running = !mihomo::find_pipes(mihomo::VERGE_PIPES).is_empty()
            || !mihomo::find_pipes(mihomo::CLASH_MI_PIPES).is_empty();
        p
    }

    pub async fn status(&self) -> TakeoverStatus {
        let cfg = self.adapters.config();
        let rt = self.rt.lock().await;
        TakeoverStatus {
            enabled: cfg.takeover,
            mode: cfg.mode,
            effective: rt.effective.unwrap_or(Effective::Off),
            problem: rt.problem.clone(),
            port: cfg.proxy.port,
            entry: self.entry.status().await,
            clash: rt.clash.clone(),
            sysproxy: rt.sysproxy.clone(),
            verge: rt.verge.clone(),
            kernel_standby: rt.kernel_standby,
            clash_settings: ClashSettingsView {
                controller: cfg.clash.controller.clone(),
                has_secret: !cfg.clash.secret.is_empty(),
                group: cfg.clash.group.clone(),
                target: cfg.clash.target.clone(),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overridden_message_names_the_culprit() {
        let st = |e: Option<&str>| SysProxyState {
            overridden: true,
            error: e.map(String::from),
            ..Default::default()
        };
        let p = overridden_problem(&st(Some("127.0.0.1:7897")));
        assert_eq!(p.code, errcode::T_SYSPROXY_OVERRIDDEN);
        assert!(p.message.contains("127.0.0.1:7897") && p.message.contains("Clash Verge"));
        assert!(
            overridden_problem(&st(None))
                .message
                .starts_with("系统代理已被其他程序修改")
        );
    }

    #[test]
    fn pipe_name_is_stable_and_scoped() {
        let a = crate::kernel::controller_pipe();
        assert_eq!(a, crate::kernel::controller_pipe());
        assert!(a.starts_with(r"\\.\pipe\venet-mihomo-"), "{a}");
    }
}
