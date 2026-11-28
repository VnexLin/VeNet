//! The control handshake file written at service install time.
//!
//! The service reads it to know where to listen and which token to accept; the
//! GUI reads it to know where to connect and which token to send. Its directory
//! ACL only lets SYSTEM, Administrators and the installing user read it.

use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ControlInfo {
    /// `ip:port` the control API listens on. Always a loopback address.
    pub listen: String,
    /// Bearer token required on every API request (64 hex chars).
    pub token: String,
}

#[derive(Debug, thiserror::Error)]
pub enum ControlError {
    #[error("控制文件不存在：{0}")]
    NotFound(String),
    #[error("没有权限读取控制文件：{0}")]
    PermissionDenied(String),
    #[error("读取控制文件失败：{0}")]
    Io(#[from] std::io::Error),
    #[error("控制文件格式错误：{0}")]
    Parse(#[from] serde_json::Error),
    #[error("控制文件中的监听地址必须是回环地址：{0}")]
    NotLoopback(String),
}

impl ControlInfo {
    pub fn load(path: &Path) -> Result<Self, ControlError> {
        let text = std::fs::read_to_string(path).map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => ControlError::NotFound(path.display().to_string()),
            std::io::ErrorKind::PermissionDenied => {
                ControlError::PermissionDenied(path.display().to_string())
            }
            _ => ControlError::Io(e),
        })?;
        let info: ControlInfo = serde_json::from_str(&text)?;
        info.validate()?;
        Ok(info)
    }

    pub fn save(&self, path: &Path) -> Result<(), ControlError> {
        self.validate()?;
        let text = serde_json::to_string_pretty(self)?;
        // Write-then-rename so a reader never sees a half-written file.
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, text)?;
        std::fs::rename(&tmp, path)?;
        Ok(())
    }

    pub fn validate(&self) -> Result<(), ControlError> {
        let addr: std::net::SocketAddr = self
            .listen
            .parse()
            .map_err(|_| ControlError::NotLoopback(self.listen.clone()))?;
        if !addr.ip().is_loopback() {
            return Err(ControlError::NotLoopback(self.listen.clone()));
        }
        Ok(())
    }

    /// `http://127.0.0.1:port`
    pub fn base_url(&self) -> String {
        format!("http://{}", self.listen)
    }
}
