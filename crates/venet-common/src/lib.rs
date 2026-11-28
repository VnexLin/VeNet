//! Shared pieces used by both the VeNet core service (`venet-core.exe`) and
//! the GUI (`VeNet.exe`): constants, on-disk locations, the control-API
//! handshake file, API payload types and small Win32 helpers.

pub mod api;
pub mod control;
pub mod errcode;
pub mod paths;

#[cfg(windows)]
pub mod elevate;
#[cfg(windows)]
pub mod security;
#[cfg(windows)]
pub mod svc;

/// Windows service key name (what `sc.exe` sees).
pub const SERVICE_NAME: &str = "VeNetCore";
/// Human-readable service name shown in services.msc.
pub const SERVICE_DISPLAY_NAME: &str = "VeNet Core";
/// Service description shown in services.msc.
pub const SERVICE_DESCRIPTION: &str =
    "VeNet 网络并线内核：管理已注册网卡、按连接调度出口并提供本地控制接口。";
/// File name of the core executable; it lives next to `VeNet.exe`.
pub const CORE_EXE_NAME: &str = "venet-core.exe";
/// Default listen address of the control API (loopback only).
pub const DEFAULT_CONTROL_LISTEN: &str = "127.0.0.1:47821";
/// Version string shared by all VeNet binaries.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
