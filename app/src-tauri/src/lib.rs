//! VeNet GUI (non-elevated). It never touches the network configuration itself:
//! it asks the core service to do so over the control API. Here on the Rust
//! side it only
//! - reports the service state (SCM query, no admin needed),
//! - starts/stops the service (allowed for the installing user),
//! - installs/uninstalls the service by launching `venet-core.exe` through UAC,
//! - hands the control-API address and token to the WebView,
//! - broadcasts WinINet "settings changed" after the core edits the system proxy.

mod startup;

use std::path::PathBuf;

use serde::Serialize;
use venet_common::api::CommandResult;
use venet_common::control::ControlInfo;
use venet_common::errcode::{self, tagged};
use venet_common::svc::{self, ServiceSnapshot};
use venet_common::{CORE_EXE_NAME, elevate, paths, security};

#[derive(Serialize)]
struct ServiceStatus {
    #[serde(flatten)]
    snapshot: ServiceSnapshot,
    /// Path of the `venet-core.exe` shipped next to this GUI.
    core_exe: String,
    core_exe_exists: bool,
    /// True when the registered service points at a different `venet-core.exe`.
    path_mismatch: bool,
}

#[derive(Serialize)]
struct ControlEndpoint {
    base_url: String,
    ws_url: String,
    token: String,
}

fn core_exe() -> Result<PathBuf, String> {
    let exe = std::env::current_exe()
        .map_err(|e| tagged(errcode::S_CORE_MISSING, format!("无法确定程序路径：{e}")))?;
    Ok(exe.with_file_name(CORE_EXE_NAME))
}

/// Normalises `"C:\x\venet-core.exe" service` to `c:\x\venet-core.exe`.
fn registered_exe(binary_path: &str) -> String {
    let s = binary_path.trim();
    let exe = if let Some(rest) = s.strip_prefix('"') {
        rest.split('"').next().unwrap_or(rest)
    } else {
        s.split(' ').next().unwrap_or(s)
    };
    exe.to_lowercase()
}

#[tauri::command]
async fn service_status() -> Result<ServiceStatus, String> {
    tauri::async_runtime::spawn_blocking(|| {
        let snapshot =
            svc::query().map_err(|e| tagged(errcode::S_QUERY, format!("查询服务状态失败：{e}")))?;
        let core = core_exe()?;
        let path_mismatch = snapshot
            .binary_path
            .as_deref()
            .map(|p| registered_exe(p) != core.display().to_string().to_lowercase())
            .unwrap_or(false);
        Ok(ServiceStatus {
            core_exe_exists: core.is_file(),
            core_exe: core.display().to_string(),
            path_mismatch,
            snapshot,
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn service_start() -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(|| {
        svc::start().map_err(|e| tagged(errcode::S_START, format!("启动服务失败：{e}")))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn service_stop() -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(|| {
        svc::stop().map_err(|e| tagged(errcode::S_STOP, format!("停止服务失败：{e}")))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Runs `venet-core.exe <args> --result-file <tmp>` elevated and reads the result.
fn run_core_elevated(mut args: Vec<String>) -> Result<CommandResult, String> {
    let exe = core_exe()?;
    if !exe.is_file() {
        return Err(tagged(
            errcode::S_CORE_MISSING,
            format!("找不到内核程序：{}", exe.display()),
        ));
    }
    let result_file =
        std::env::temp_dir().join(format!("venet-{}-{}.json", std::process::id(), args[0]));
    let _ = std::fs::remove_file(&result_file);
    args.push("--result-file".into());
    args.push(result_file.display().to_string());

    let code = elevate::run_elevated(&exe, &args).map_err(|e| match e {
        elevate::ElevateError::Cancelled => tagged(errcode::S_UAC_CANCELLED, e),
        _ => tagged(errcode::S_ELEVATE, e),
    })?;
    let parsed = std::fs::read_to_string(&result_file)
        .ok()
        .and_then(|t| serde_json::from_str::<CommandResult>(&t).ok());
    let _ = std::fs::remove_file(&result_file);
    let mut r = parsed.unwrap_or_else(|| CommandResult {
        ok: code == 0,
        message: if code == 0 {
            "完成".into()
        } else {
            format!("内核进程退出码 {code}")
        },
    });
    if !r.ok {
        r.message = tagged(errcode::S_INSTALL, &r.message);
    }
    Ok(r)
}

#[tauri::command]
async fn service_install(auto_start: bool) -> Result<CommandResult, String> {
    tauri::async_runtime::spawn_blocking(move || {
        // Pass our own SID: with over-the-shoulder elevation the elevated
        // process runs as a different (admin) account.
        let sid = security::current_user_sid()
            .map_err(|e| tagged(errcode::S_USER_SID, format!("获取当前用户 SID 失败：{e}")))?;
        let mut args = vec!["install".to_string(), "--user-sid".into(), sid];
        if auto_start {
            args.push("--auto-start".into());
        }
        run_core_elevated(args)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn service_uninstall(purge: bool) -> Result<CommandResult, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let mut args = vec!["uninstall".to_string()];
        if purge {
            args.push("--purge".into());
        }
        run_core_elevated(args)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
fn control_endpoint() -> Result<ControlEndpoint, String> {
    let info = ControlInfo::load(&paths::control_file())
        .map_err(|e| tagged(errcode::C_CONTROL_FILE, format!("读取控制文件失败：{e}")))?;
    Ok(ControlEndpoint {
        base_url: info.base_url(),
        ws_url: format!("ws://{}/api/v1/ws", info.listen),
        token: info.token,
    })
}

/// Tells WinINet in this user session that proxy settings changed, so running
/// programs re-read them right away (the core edits the registry as SYSTEM).
#[tauri::command]
fn refresh_system_proxy() -> Result<(), String> {
    use windows::Win32::Networking::WinInet::{
        INTERNET_OPTION_REFRESH, INTERNET_OPTION_SETTINGS_CHANGED, InternetSetOptionW,
    };
    unsafe {
        InternetSetOptionW(None, INTERNET_OPTION_SETTINGS_CHANGED, None, 0).map_err(|e| {
            tagged(
                errcode::S_REFRESH_PROXY,
                format!("通知代理设置变更失败：{e}"),
            )
        })?;
        InternetSetOptionW(None, INTERNET_OPTION_REFRESH, None, 0)
            .map_err(|e| tagged(errcode::S_REFRESH_PROXY, format!("刷新代理设置失败：{e}")))?;
    }
    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        // A second launch (e.g. from the Start menu while autostarted) shows
        // the running window instead of opening another VeNet.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            startup::show_main(app);
        }))
        .setup(|app| {
            startup::setup_tray(app.handle())?;
            // The window starts hidden; show it unless started with --silent.
            if !startup::started_silent() {
                startup::show_main(app.handle());
            }
            Ok(())
        })
        .on_window_event(startup::on_window_event)
        .invoke_handler(tauri::generate_handler![
            startup::autostart_get,
            startup::autostart_set,
            startup::set_close_to_tray,
            service_status,
            service_start,
            service_stop,
            service_install,
            service_uninstall,
            control_endpoint,
            refresh_system_proxy
        ])
        .run(tauri::generate_context!())
        .expect("failed to run VeNet");
}

#[cfg(test)]
mod tests {
    use super::registered_exe;

    #[test]
    fn parses_registered_path() {
        assert_eq!(
            registered_exe(r#""C:\A B\venet-core.exe" service"#),
            r"c:\a b\venet-core.exe"
        );
        assert_eq!(
            registered_exe(r"C:\x\venet-core.exe service"),
            r"c:\x\venet-core.exe"
        );
    }
}
