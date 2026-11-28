//! Core configuration persisted to `%ProgramData%\VeNet\config.json`.
//! Only the core writes it; the GUI changes it through the control API.

use std::path::Path;

use anyhow::Context as _;
use serde::{Deserialize, Serialize};

use crate::netif::classify::AdapterKind;
use crate::netif::metric::{Family, MetricState};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CoreConfig {
    #[serde(default)]
    pub adapters: Vec<RegisteredAdapter>,
    /// Metric changes that could not be restored because the interface was
    /// offline; retried whenever it shows up again.
    #[serde(default)]
    pub pending_restores: Vec<MetricChange>,
    #[serde(default)]
    pub proxy: ProxyConfig,
}

/// Local proxy entry point (SOCKS5). Off until the user turns it on.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ProxyConfig {
    pub enabled: bool,
    /// Loopback only: the entry has no authentication.
    pub listen: String,
}

pub const DEFAULT_PROXY_LISTEN: &str = "127.0.0.1:10810";

impl Default for ProxyConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            listen: DEFAULT_PROXY_LISTEN.to_string(),
        }
    }
}

impl ProxyConfig {
    pub fn validate(&self) -> anyhow::Result<std::net::SocketAddr> {
        let addr: std::net::SocketAddr = self.listen.trim().parse().map_err(|_| {
            anyhow::anyhow!("监听地址格式应为 IP:端口，例如 {DEFAULT_PROXY_LISTEN}")
        })?;
        if !addr.ip().is_loopback() {
            anyhow::bail!("代理入口没有认证，只允许监听本机回环地址（127.0.0.1 或 ::1）");
        }
        if addr.port() == 0 {
            anyhow::bail!("端口不能为 0");
        }
        Ok(addr)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RegisteredAdapter {
    pub id: String,
    /// Friendly name at registration time (display only).
    pub display_name: String,
    pub description: String,
    pub kind: AdapterKind,
    /// Interface GUIDs this registration has been bound to. A re-plugged phone
    /// may come back as a new interface; it is appended here when recognised.
    pub known_guids: Vec<String>,
    /// Raise this adapter's metric so the system default route stays elsewhere.
    pub manage_metric: bool,
    pub target_metric: u32,
    pub registered_at_ms: u64,
    /// Original values of every metric VeNet changed for this registration.
    #[serde(default)]
    pub metric_changes: Vec<MetricChange>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct MetricChange {
    pub guid: String,
    /// Friendly name when changed (for messages only).
    pub name: String,
    pub family: Family,
    pub original: MetricState,
    pub applied: u32,
}

impl CoreConfig {
    /// Missing file → empty config. A corrupt file is moved aside (never silently lost).
    pub fn load(path: &Path) -> anyhow::Result<Self> {
        let text = match std::fs::read_to_string(path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(e).with_context(|| format!("读取 {} 失败", path.display())),
        };
        match serde_json::from_str(&text) {
            Ok(cfg) => Ok(cfg),
            Err(e) => {
                let ts = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_secs())
                    .unwrap_or(0);
                let backup = path.with_extension(format!("json.bad-{ts}"));
                std::fs::rename(path, &backup).with_context(|| {
                    format!("配置文件损坏（{e}），且无法备份到 {}", backup.display())
                })?;
                tracing::warn!(
                    "配置文件损坏（{e}），已备份到 {} 并使用空配置",
                    backup.display()
                );
                Ok(Self::default())
            }
        }
    }

    pub fn save(&self, path: &Path) -> anyhow::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_string_pretty(self)?)
            .with_context(|| format!("写入 {} 失败", tmp.display()))?;
        std::fs::rename(&tmp, path).with_context(|| format!("写入 {} 失败", path.display()))?;
        Ok(())
    }
}
