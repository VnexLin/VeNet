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
    /// "接管网络": when on, the SOCKS5 entry runs and Clash's `VeNet` group
    /// is pointed at VeNet; when off, Clash goes back to DIRECT.
    #[serde(default)]
    pub takeover: bool,
    #[serde(default)]
    pub mode: TakeoverMode,
    #[serde(default)]
    pub clash: ClashConfig,
    /// Original Windows proxy settings while VeNet's system proxy is active.
    #[serde(default)]
    pub sysproxy_backup: Option<crate::sysproxy::SysProxyBackup>,
    /// Clash Verge's original global script while VeNet's block is injected;
    /// written back when the takeover ends.
    #[serde(default)]
    pub verge_backup: Option<crate::clash_script::VergeBackup>,
    /// VeNet's virtual adapter was installed by the user; the core re-creates
    /// it on every start.
    #[serde(default)]
    pub vnic_installed: bool,
    /// Legacy (before backups): script file carrying VeNet's block. Only read
    /// to remove that block; never set any more.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verge_injected: Option<String>,
}

/// How "接管网络" gets traffic into VeNet.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TakeoverMode {
    /// VeNet takes over by itself (system proxy now, its own TUN later).
    #[default]
    #[serde(alias = "auto", alias = "system_proxy")]
    System,
    /// Clash Verge Rev: VeNet injects a forwarding block into its global
    /// extension script; Clash's DIRECT traffic is handed to VeNet.
    #[serde(alias = "clash")]
    ClashVerge,
    /// Clash Mi (mihomo): linked through its controller; script applied by the user.
    ClashMi,
}

/// Local SOCKS5 entry. Always bound to 127.0.0.1 (it has no authentication);
/// only the port is configurable.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ProxyConfig {
    #[serde(default = "default_port")]
    pub port: u16,
}

pub const DEFAULT_PROXY_PORT: u16 = 10823;

fn default_port() -> u16 {
    DEFAULT_PROXY_PORT
}

impl Default for ProxyConfig {
    fn default() -> Self {
        Self {
            port: DEFAULT_PROXY_PORT,
        }
    }
}

impl ProxyConfig {
    pub fn listen_addr(&self) -> anyhow::Result<std::net::SocketAddr> {
        if self.port < 1024 {
            anyhow::bail!("端口需在 1024–65535 之间");
        }
        Ok(std::net::SocketAddr::from(([127, 0, 0, 1], self.port)))
    }
}

/// How the core reaches mihomo (Clash) to flip the `VeNet` group.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ClashConfig {
    /// Empty = find Clash Verge's named pipe automatically. Otherwise a
    /// loopback `host:port` (external-controller) or a `\\.\pipe\...` path.
    #[serde(default)]
    pub controller: String,
    #[serde(default)]
    pub secret: String,
    /// Select group the takeover switch flips.
    #[serde(default = "default_group")]
    pub group: String,
    /// Member of `group` that leads to VeNet (a fallback group with DIRECT behind it).
    #[serde(default = "default_target")]
    pub target: String,
}

pub const DEFAULT_CLASH_GROUP: &str = "VeNet";
pub const DEFAULT_CLASH_TARGET: &str = "VeNet-Auto";

fn default_group() -> String {
    DEFAULT_CLASH_GROUP.into()
}

fn default_target() -> String {
    DEFAULT_CLASH_TARGET.into()
}

impl Default for ClashConfig {
    fn default() -> Self {
        Self {
            controller: String::new(),
            secret: String::new(),
            group: default_group(),
            target: default_target(),
        }
    }
}

fn default_true() -> bool {
    true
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
    /// Disabled registrations stay registered (metric kept) but carry no traffic.
    #[serde(default = "default_true")]
    pub enabled: bool,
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
