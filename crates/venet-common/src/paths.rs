//! On-disk locations.
//!
//! Everything lives under one data directory, `%ProgramData%\VeNet` by default.
//! Setting `VENET_DATA_DIR` overrides it (for development and tests only; the
//! installed service always uses the default).

use std::path::PathBuf;

pub const DATA_DIR_ENV: &str = "VENET_DATA_DIR";

/// Root data directory.
pub fn data_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os(DATA_DIR_ENV).filter(|v| !v.is_empty()) {
        return PathBuf::from(dir);
    }
    let base = std::env::var_os("ProgramData")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\ProgramData"));
    base.join("VeNet")
}

/// Control-API handshake file (listen address + access token).
pub fn control_file() -> PathBuf {
    data_dir().join("control.json")
}

/// Core configuration (registered adapters, scheduler settings, ...).
pub fn config_file() -> PathBuf {
    data_dir().join("config.json")
}

/// Directory for rolling core logs.
pub fn logs_dir() -> PathBuf {
    data_dir().join("logs")
}
