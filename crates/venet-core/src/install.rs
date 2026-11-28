//! Service registration and removal. Both require administrator rights.
//!
//! Install:
//! 1. Create `%ProgramData%\VeNet` with a protected ACL (SYSTEM / Administrators
//!    full control, the GUI user read-only) and write `control.json`.
//! 2. Create or update the `VeNetCore` service (LocalSystem, own process,
//!    `venet-core.exe service`), set its description and restart-on-failure.
//! 3. Grant the GUI user start/stop rights on the service.
//! 4. Start (or restart) it unless `--no-start`.
//!
//! Uninstall: stop the service, wait for it to exit, delete it, and with
//! `--purge` remove the data directory.

use std::ffi::OsString;
use std::path::Path;
use std::time::{Duration, Instant};

use anyhow::{Context as _, bail};
use venet_common::control::{ControlError, ControlInfo};
use venet_common::security::{self, SecurityDescriptor};
use venet_common::{
    DEFAULT_CONTROL_LISTEN, SERVICE_DESCRIPTION, SERVICE_DISPLAY_NAME, SERVICE_NAME, paths,
};
use windows::Win32::Security::DACL_SECURITY_INFORMATION;
use windows::Win32::System::Services::{SC_MANAGER_CONNECT, SetServiceObjectSecurity};
use windows_service::service::{
    ServiceAccess, ServiceAction, ServiceActionType, ServiceErrorControl, ServiceFailureActions,
    ServiceFailureResetPeriod, ServiceInfo, ServiceStartType, ServiceState, ServiceType,
};
use windows_service::service_manager::{ServiceManager, ServiceManagerAccess};

use crate::runtime::generate_token;

/// `WRITE_DAC` standard access right.
const WRITE_DAC: u32 = 0x0004_0000;

pub struct InstallOptions {
    pub user_sid: Option<String>,
    pub auto_start: bool,
    pub start: bool,
}

pub struct UninstallOptions {
    pub purge: bool,
}

fn require_admin() -> anyhow::Result<()> {
    if !security::is_elevated() {
        bail!(
            "需要管理员权限，请通过 VeNet 界面安装/卸载（会弹出 UAC 授权），或在管理员终端中运行"
        );
    }
    Ok(())
}

/// Waits for a service just started to reach Running and stay there for a
/// moment (it reports Running before binding its ports). Fails fast when it
/// stops instead, with its exit code and where to look.
fn wait_until_running(service: &windows_service::service::Service) -> anyhow::Result<()> {
    let deadline = Instant::now() + Duration::from_secs(15);
    let mut running_since: Option<Instant> = None;
    loop {
        let status = service.query_status()?;
        match status.current_state {
            ServiceState::Running => {
                let since = *running_since.get_or_insert_with(Instant::now);
                if since.elapsed() >= Duration::from_secs(2) {
                    return Ok(());
                }
                std::thread::sleep(Duration::from_millis(200));
            }
            ServiceState::Stopped => bail!(
                "服务启动后立即退出（退出码 {:?}）。原因见日志 {}",
                status.exit_code,
                paths::logs_dir().display()
            ),
            state if Instant::now() >= deadline => {
                bail!("等待服务启动超时（当前 {state:?}）")
            }
            _ => std::thread::sleep(Duration::from_millis(200)),
        }
    }
}

/// The control address from control.json when something already listens on
/// it, e.g. a console-mode core started by dev.cmd.
fn control_port_in_use() -> Option<String> {
    let listen = ControlInfo::load(&paths::control_file())
        .map(|i| i.listen)
        .unwrap_or_else(|_| DEFAULT_CONTROL_LISTEN.to_string());
    match std::net::TcpListener::bind(&listen) {
        Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => Some(listen),
        _ => None,
    }
}

fn wait_for_state(
    service: &windows_service::service::Service,
    target: ServiceState,
    timeout: Duration,
) -> anyhow::Result<()> {
    let deadline = Instant::now() + timeout;
    loop {
        let state = service.query_status()?.current_state;
        if state == target {
            return Ok(());
        }
        if Instant::now() >= deadline {
            bail!("等待服务进入 {target:?} 状态超时（当前 {state:?}）");
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// Default service DACL plus start/stop/query rights for `sid`.
fn service_sddl(sid: &str) -> String {
    format!(
        "D:(A;;CCLCSWRPWPDTLOCRRC;;;SY)(A;;CCDCLCSWRPWPDTLOCRSDRCWDWO;;;BA)\
         (A;;CCLCSWLOCRRC;;;IU)(A;;CCLCSWLOCRRC;;;SU)(A;;CCLCSWRPWPDTLOCRRC;;;{sid})"
    )
}

fn grant_user_control(sid: &str) -> anyhow::Result<()> {
    let svc = venet_common::svc::open_service(SC_MANAGER_CONNECT, WRITE_DAC)?
        .context("服务刚创建却无法打开")?;
    let sd = SecurityDescriptor::from_sddl(&service_sddl(sid)).context("构造服务安全描述符失败")?;
    unsafe { SetServiceObjectSecurity(svc.raw(), DACL_SECURITY_INFORMATION, sd.as_raw()) }
        .context("设置服务权限失败")?;
    Ok(())
}

fn write_control_file() -> anyhow::Result<()> {
    let path = paths::control_file();
    // Keep an existing valid token so a reinstall does not break a running GUI.
    let info = match ControlInfo::load(&path) {
        Ok(info) => info,
        Err(ControlError::NotFound(_))
        | Err(ControlError::Parse(_))
        | Err(ControlError::NotLoopback(_)) => ControlInfo {
            listen: DEFAULT_CONTROL_LISTEN.to_string(),
            token: generate_token()?,
        },
        Err(e) => return Err(e).context("读取已有控制文件失败"),
    };
    info.save(&path)
        .with_context(|| format!("写入 {} 失败", path.display()))?;
    Ok(())
}

pub fn install(opts: InstallOptions) -> anyhow::Result<String> {
    require_admin()?;
    let sid = match opts.user_sid {
        Some(s) => s,
        None => security::current_user_sid().context("获取当前用户 SID 失败")?,
    };
    if !security::is_valid_sid_string(&sid) {
        bail!("无效的用户 SID：{sid}");
    }

    let data_dir = paths::data_dir();
    security::create_private_dir(&data_dir, &sid).map_err(anyhow::Error::msg)?;
    std::fs::create_dir_all(paths::logs_dir()).context("创建日志目录失败")?;
    write_control_file()?;

    let exe = std::env::current_exe().context("获取 venet-core.exe 路径失败")?;
    let info = ServiceInfo {
        name: OsString::from(SERVICE_NAME),
        display_name: OsString::from(SERVICE_DISPLAY_NAME),
        service_type: ServiceType::OWN_PROCESS,
        start_type: if opts.auto_start {
            ServiceStartType::AutoStart
        } else {
            ServiceStartType::OnDemand
        },
        error_control: ServiceErrorControl::Normal,
        executable_path: exe.clone(),
        launch_arguments: vec![OsString::from("service")],
        dependencies: vec![],
        account_name: None, // LocalSystem
        account_password: None,
    };

    let manager = ServiceManager::local_computer(
        None::<&str>,
        ServiceManagerAccess::CONNECT | ServiceManagerAccess::CREATE_SERVICE,
    )
    .context("打开服务管理器失败")?;
    let access = ServiceAccess::QUERY_STATUS
        | ServiceAccess::CHANGE_CONFIG
        | ServiceAccess::START
        | ServiceAccess::STOP;
    let (service, existed) = match manager.open_service(SERVICE_NAME, access) {
        Ok(svc) => {
            svc.change_config(&info).context("更新服务配置失败")?;
            (svc, true)
        }
        Err(_) => (
            manager
                .create_service(&info, access)
                .context("创建服务失败")?,
            false,
        ),
    };

    service
        .set_description(SERVICE_DESCRIPTION)
        .context("设置服务描述失败")?;
    service
        .update_failure_actions(ServiceFailureActions {
            reset_period: ServiceFailureResetPeriod::After(Duration::from_secs(86_400)),
            reboot_msg: None,
            command: None,
            actions: Some(vec![
                ServiceAction {
                    action_type: ServiceActionType::Restart,
                    delay: Duration::from_secs(5),
                },
                ServiceAction {
                    action_type: ServiceActionType::Restart,
                    delay: Duration::from_secs(15),
                },
                ServiceAction {
                    action_type: ServiceActionType::None,
                    delay: Duration::ZERO,
                },
            ]),
        })
        .context("设置服务失败重启策略失败")?;
    service
        .set_failure_actions_on_non_crash_failures(true)
        .context("设置服务失败重启策略失败")?;
    grant_user_control(&sid)?;

    let mut started = false;
    let mut note = String::new();
    if opts.start {
        if service.query_status()?.current_state != ServiceState::Stopped {
            // Reinstall over a running instance: restart so the new config/binary take effect.
            service.stop().context("停止旧服务失败")?;
            wait_for_state(&service, ServiceState::Stopped, Duration::from_secs(20))?;
        }
        if let Some(addr) = control_port_in_use() {
            // Starting would only crash-loop the service on the busy port.
            note = format!(
                "
未启动：控制端口 {addr} 已被其他进程占用（通常是 dev.cmd 启动的调试内核）。关闭调试内核后，在设置里点击“启动”即可。"
            );
        } else {
            service.start::<&str>(&[]).context("启动服务失败")?;
            wait_until_running(&service)?;
            started = true;
        }
    }

    Ok(format!(
        "服务 {SERVICE_NAME} 已{}（{}，{}）：{}",
        if existed { "更新" } else { "安装" },
        if opts.auto_start {
            "开机自启"
        } else {
            "手动启动"
        },
        if started { "已启动" } else { "未启动" },
        exe.display()
    ) + &note)
}

fn remove_dir_with_retry(dir: &Path) -> anyhow::Result<()> {
    // Log files may be held for a moment after the service process exits.
    let mut last = None;
    for _ in 0..10 {
        match std::fs::remove_dir_all(dir) {
            Ok(()) => return Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => last = Some(e),
        }
        std::thread::sleep(Duration::from_millis(300));
    }
    Err(last.unwrap()).with_context(|| format!("删除数据目录 {} 失败", dir.display()))
}

pub fn uninstall(opts: UninstallOptions) -> anyhow::Result<String> {
    require_admin()?;
    let manager = ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT)
        .context("打开服务管理器失败")?;

    let mut removed = false;
    if let Ok(service) = manager.open_service(
        SERVICE_NAME,
        ServiceAccess::QUERY_STATUS | ServiceAccess::STOP | ServiceAccess::DELETE,
    ) {
        if service.query_status()?.current_state != ServiceState::Stopped {
            service.stop().context("停止服务失败")?;
            wait_for_state(&service, ServiceState::Stopped, Duration::from_secs(20))?;
        }
        service.delete().context("删除服务失败")?;
        removed = true;
    }

    // The service is stopped now, so nothing re-applies metrics behind our back:
    // unregister every adapter and restore what VeNet changed.
    let released = match crate::adapters::release_all_for_uninstall() {
        Ok(lines) => lines,
        Err(e) => vec![format!("恢复网卡设置失败：{e:#}")],
    };

    let data_dir = paths::data_dir();
    if opts.purge {
        remove_dir_with_retry(&data_dir)?;
    }

    let summary = match (removed, opts.purge) {
        (true, true) => format!(
            "服务 {SERVICE_NAME} 已卸载，数据目录 {} 已删除",
            data_dir.display()
        ),
        (true, false) => format!(
            "服务 {SERVICE_NAME} 已卸载，数据目录 {} 已保留",
            data_dir.display()
        ),
        (false, true) => format!("服务未安装；数据目录 {} 已删除", data_dir.display()),
        (false, false) => "服务未安装，无需卸载".to_string(),
    };
    Ok(std::iter::once(summary)
        .chain(released)
        .collect::<Vec<_>>()
        .join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sddl_is_parseable() {
        SecurityDescriptor::from_sddl(&service_sddl("S-1-5-21-1-2-3-1001")).unwrap();
    }
}
