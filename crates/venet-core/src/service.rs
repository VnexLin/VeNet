//! Windows service entry point (runs as LocalSystem under the SCM).

use std::ffi::OsString;
use std::time::Duration;

use anyhow::Context as _;
use venet_common::{SERVICE_NAME, paths};
use windows_service::service::{
    ServiceControl, ServiceControlAccept, ServiceExitCode, ServiceState, ServiceStatus, ServiceType,
};
use windows_service::service_control_handler::{self, ServiceControlHandlerResult};
use windows_service::{define_windows_service, service_dispatcher};

use crate::logging;
use crate::runtime::{self, Mode};

define_windows_service!(ffi_service_main, service_main);

/// Hands the thread to the SCM dispatcher. Fails when not started by the SCM.
pub fn run_dispatcher() -> anyhow::Result<()> {
    service_dispatcher::start(SERVICE_NAME, ffi_service_main).context("连接服务管理器失败")
}

fn service_main(_args: Vec<OsString>) {
    let _guard = logging::init_service(&paths::logs_dir()).ok();
    if let Err(e) = run_service() {
        tracing::error!("服务异常退出：{e:#}");
    }
}

fn status(
    state: ServiceState,
    accept: ServiceControlAccept,
    exit: ServiceExitCode,
    wait: Duration,
) -> ServiceStatus {
    ServiceStatus {
        service_type: ServiceType::OWN_PROCESS,
        current_state: state,
        controls_accepted: accept,
        exit_code: exit,
        checkpoint: 0,
        wait_hint: wait,
        process_id: None,
    }
}

fn run_service() -> anyhow::Result<()> {
    let (stop_tx, stop_rx) = tokio::sync::watch::channel(false);
    let handler = move |control| match control {
        ServiceControl::Stop | ServiceControl::Shutdown => {
            let _ = stop_tx.send(true);
            ServiceControlHandlerResult::NoError
        }
        ServiceControl::Interrogate => ServiceControlHandlerResult::NoError,
        _ => ServiceControlHandlerResult::NotImplemented,
    };
    let handle =
        service_control_handler::register(SERVICE_NAME, handler).context("注册服务控制回调失败")?;
    handle.set_service_status(status(
        ServiceState::StartPending,
        ServiceControlAccept::empty(),
        ServiceExitCode::Win32(0),
        Duration::from_secs(10),
    ))?;

    let result = (|| -> anyhow::Result<()> {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()?;
        rt.block_on(async {
            let mut stop_rx = stop_rx;
            handle.set_service_status(status(
                ServiceState::Running,
                ServiceControlAccept::STOP | ServiceControlAccept::SHUTDOWN,
                ServiceExitCode::Win32(0),
                Duration::ZERO,
            ))?;
            runtime::serve(Mode::Service, async move {
                let _ = stop_rx.wait_for(|stop| *stop).await;
                tracing::info!("收到服务停止请求");
            })
            .await
        })
    })();

    if let Err(e) = &result {
        tracing::error!("内核异常退出：{e:#}");
    }
    // A non-zero service-specific code lets the SCM failure actions restart us.
    let exit = if result.is_ok() {
        ServiceExitCode::Win32(0)
    } else {
        ServiceExitCode::ServiceSpecific(1)
    };
    handle.set_service_status(status(
        ServiceState::Stopped,
        ServiceControlAccept::empty(),
        exit,
        Duration::ZERO,
    ))?;
    result
}
