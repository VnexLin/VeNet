//! Run a program elevated through the UAC prompt and wait for it.
//!
//! Used by the GUI for `venet-core install` / `uninstall`. The UAC dialog is
//! the only place where the user grants administrator rights.

use std::path::Path;

use windows::Win32::Foundation::{CloseHandle, ERROR_CANCELLED, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{GetExitCodeProcess, INFINITE, WaitForSingleObject};
use windows::Win32::UI::Shell::{
    SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW,
};
use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;
use windows::core::{HSTRING, PCWSTR, w};

#[derive(Debug, thiserror::Error)]
pub enum ElevateError {
    #[error("已取消管理员授权")]
    Cancelled,
    #[error("启动提权进程失败：{0}")]
    Launch(windows::core::Error),
    #[error("等待提权进程失败：{0}")]
    Wait(windows::core::Error),
}

/// Quotes one argument following the `CommandLineToArgvW` rules.
pub fn quote_arg(arg: &str) -> String {
    if !arg.is_empty() && !arg.contains([' ', '\t', '\n', '\u{b}', '"']) {
        return arg.to_string();
    }
    let mut out = String::from("\"");
    let mut backslashes = 0usize;
    for c in arg.chars() {
        match c {
            '\\' => backslashes += 1,
            '"' => {
                out.extend(std::iter::repeat_n('\\', backslashes * 2 + 1));
                out.push('"');
                backslashes = 0;
            }
            _ => {
                out.extend(std::iter::repeat_n('\\', backslashes));
                out.push(c);
                backslashes = 0;
            }
        }
    }
    out.extend(std::iter::repeat_n('\\', backslashes * 2));
    out.push('"');
    out
}

/// Runs `exe args...` with the `runas` verb (UAC prompt), hidden, and blocks
/// until it exits. Returns the process exit code.
pub fn run_elevated(exe: &Path, args: &[String]) -> Result<u32, ElevateError> {
    let file = HSTRING::from(exe.as_os_str());
    let params = HSTRING::from(
        args.iter()
            .map(|a| quote_arg(a))
            .collect::<Vec<_>>()
            .join(" "),
    );
    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: PCWSTR(params.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    unsafe {
        if let Err(e) = ShellExecuteExW(&mut info) {
            if e.code() == ERROR_CANCELLED.to_hresult() {
                return Err(ElevateError::Cancelled);
            }
            return Err(ElevateError::Launch(e));
        }
        let process = info.hProcess;
        if process.is_invalid() {
            return Err(ElevateError::Launch(windows::core::Error::from_thread()));
        }
        let wait = WaitForSingleObject(process, INFINITE);
        let result = if wait == WAIT_OBJECT_0 {
            let mut code = 0u32;
            GetExitCodeProcess(process, &mut code)
                .map(|_| code)
                .map_err(ElevateError::Wait)
        } else {
            Err(ElevateError::Wait(windows::core::Error::from_thread()))
        };
        let _ = CloseHandle(process);
        result
    }
}

#[cfg(test)]
mod tests {
    use super::quote_arg;

    #[test]
    fn quoting() {
        assert_eq!(quote_arg("install"), "install");
        assert_eq!(quote_arg(""), "\"\"");
        assert_eq!(quote_arg(r"C:\Program Files\x"), r#""C:\Program Files\x""#);
        assert_eq!(quote_arg(r"C:\a b\"), r#""C:\a b\\""#);
        assert_eq!(quote_arg(r#"say "hi""#), r#""say \"hi\"""#);
    }
}
