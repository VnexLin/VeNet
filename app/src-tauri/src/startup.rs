//! Startup behaviour of the GUI: launch at login (per-user `Run` key),
//! silent start (`--silent`: tray icon only), close-to-tray, and the tray menu.
//!
//! The `Run` entry is the only system change here; it is written and removed
//! only through the toggle in Settings (user scope, no admin rights).

use std::sync::atomic::{AtomicBool, Ordering};

use serde::Serialize;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, WindowEvent};
use venet_common::errcode::tagged;
use windows::Win32::Foundation::ERROR_FILE_NOT_FOUND;
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_SZ, RegCloseKey, RegDeleteValueW,
    RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
};
use windows::core::{HSTRING, PCWSTR, w};

/// Command-line flag for a start with only the tray icon.
pub const SILENT_ARG: &str = "--silent";
const RUN_KEY: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
const RUN_VALUE: PCWSTR = w!("VeNet");
const ERR: &str = venet_common::errcode::S_AUTOSTART;

/// Hide instead of exit when the window is closed (set from the GUI's prefs).
static CLOSE_TO_TRAY: AtomicBool = AtomicBool::new(true);

pub fn started_silent() -> bool {
    std::env::args().any(|a| a == SILENT_ARG)
}

pub fn show_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
}

/// Tray icon with "show" / "quit"; left click shows the window.
pub fn setup_tray(app: &AppHandle) -> tauri::Result<()> {
    let show = MenuItem::with_id(app, "show", "显示 VeNet", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "退出 VeNet", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&show, &quit])?;
    let mut tray = TrayIconBuilder::with_id("main")
        .tooltip("VeNet")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, e| match e.id().as_ref() {
            "show" => show_main(app),
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, e| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = e
            {
                show_main(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    tray.build(app)?;
    Ok(())
}

/// Closing the main window hides it to the tray (unless turned off).
pub fn on_window_event(window: &tauri::Window, event: &WindowEvent) {
    if let WindowEvent::CloseRequested { api, .. } = event
        && window.label() == "main"
        && CLOSE_TO_TRAY.load(Ordering::Relaxed)
    {
        api.prevent_close();
        let _ = window.hide();
    }
}

#[tauri::command]
pub fn set_close_to_tray(enabled: bool) {
    CLOSE_TO_TRAY.store(enabled, Ordering::Relaxed);
}

#[derive(Serialize)]
pub struct AutostartState {
    pub enabled: bool,
    pub silent: bool,
    /// The registered command line (may point at another copy of VeNet).
    pub command: Option<String>,
    /// The registered command starts this VeNet.exe.
    pub matches_this_exe: bool,
}

struct Key(HKEY);

impl Drop for Key {
    fn drop(&mut self) {
        unsafe {
            let _ = RegCloseKey(self.0);
        }
    }
}

fn open_run(access: windows::Win32::System::Registry::REG_SAM_FLAGS) -> Result<Key, String> {
    let mut h = HKEY::default();
    unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, RUN_KEY, None, access, &mut h) }
        .ok()
        .map_err(|e| tagged(ERR, format!("打开启动项注册表失败：{e}")))?;
    Ok(Key(h))
}

fn read_run() -> Result<Option<String>, String> {
    let key = open_run(KEY_QUERY_VALUE)?;
    let mut len = 0u32;
    let r = unsafe { RegQueryValueExW(key.0, RUN_VALUE, None, None, None, Some(&mut len)) };
    if r == ERROR_FILE_NOT_FOUND {
        return Ok(None);
    }
    r.ok()
        .map_err(|e| tagged(ERR, format!("读取启动项失败：{e}")))?;
    let mut buf = vec![0u16; (len as usize).div_ceil(2)];
    unsafe {
        RegQueryValueExW(
            key.0,
            RUN_VALUE,
            None,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut len),
        )
    }
    .ok()
    .map_err(|e| tagged(ERR, format!("读取启动项失败：{e}")))?;
    let s = String::from_utf16_lossy(&buf);
    Ok(Some(s.trim_end_matches('\0').to_string()))
}

fn this_exe() -> Result<String, String> {
    std::env::current_exe()
        .map(|p| p.display().to_string())
        .map_err(|e| tagged(ERR, format!("无法确定程序路径：{e}")))
}

fn command_line(exe: &str, silent: bool) -> String {
    if silent {
        format!("\"{exe}\" {SILENT_ARG}")
    } else {
        format!("\"{exe}\"")
    }
}

#[tauri::command]
pub fn autostart_get() -> Result<AutostartState, String> {
    let cmd = read_run()?;
    let exe = this_exe()?;
    let matches = cmd
        .as_deref()
        .is_some_and(|c| c.to_lowercase().contains(&exe.to_lowercase()));
    Ok(AutostartState {
        enabled: cmd.is_some(),
        silent: cmd.as_deref().is_some_and(|c| c.contains(SILENT_ARG)),
        command: cmd,
        matches_this_exe: matches,
    })
}

#[tauri::command]
pub fn autostart_set(enabled: bool, silent: bool) -> Result<AutostartState, String> {
    let key = open_run(KEY_SET_VALUE)?;
    if enabled {
        let cmd = HSTRING::from(command_line(&this_exe()?, silent));
        let bytes =
            unsafe { std::slice::from_raw_parts(cmd.as_ptr().cast::<u8>(), (cmd.len() + 1) * 2) };
        unsafe { RegSetValueExW(key.0, RUN_VALUE, None, REG_SZ, Some(bytes)) }
            .ok()
            .map_err(|e| tagged(ERR, format!("写入启动项失败：{e}")))?;
    } else {
        let r = unsafe { RegDeleteValueW(key.0, RUN_VALUE) };
        if r != ERROR_FILE_NOT_FOUND {
            r.ok()
                .map_err(|e| tagged(ERR, format!("删除启动项失败：{e}")))?;
        }
    }
    drop(key);
    autostart_get()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_lines() {
        assert_eq!(
            command_line(r"C:\A B\VeNet.exe", false),
            r#""C:\A B\VeNet.exe""#
        );
        assert_eq!(
            command_line(r"C:\A B\VeNet.exe", true),
            r#""C:\A B\VeNet.exe" --silent"#
        );
    }

    #[test]
    fn reading_run_key_works() {
        // Read-only: the value may or may not exist.
        read_run().unwrap();
    }
}
