//! Shared start-up path for console and service mode.

use std::sync::Arc;
use std::time::Instant;

use anyhow::Context as _;
use tokio::net::TcpListener;
use venet_common::control::{ControlError, ControlInfo};
use venet_common::{DEFAULT_CONTROL_LISTEN, paths};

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
}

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
    let state = Arc::new(AppState {
        started: Instant::now(),
        mode,
        control,
        elevated: venet_common::security::is_elevated(),
    });
    tracing::info!(
        version = venet_common::VERSION,
        mode = mode.as_str(),
        listen = %state.control.listen,
        elevated = state.elevated,
        data_dir = %paths::data_dir().display(),
        "VeNet 内核已启动"
    );
    let app = api::router(state);
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown)
        .await
        .context("控制接口异常退出")?;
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
