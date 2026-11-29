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
    /// Bundled mihomo ("内置内核") settings and subscriptions.
    #[serde(default)]
    pub kernel: KernelConfig,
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
    /// The bundled mihomo ("内置内核"): VeNet runs it with the active
    /// subscription; traffic enters by its TUN or the system proxy, and its
    /// DIRECT traffic goes through VeNet's bonding.
    Builtin,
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

/// Settings of the bundled mihomo. Subscription contents live in
/// `<data>\mihomo\profiles\<id>.yaml`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct KernelConfig {
    /// mihomo's mixed (HTTP + SOCKS5) port, used by the system proxy and LAN devices.
    #[serde(default = "default_kernel_port")]
    pub mixed_port: u16,
    /// Let other devices on the LAN use the proxy (listens on all addresses).
    #[serde(default)]
    pub allow_lan: bool,
    #[serde(default)]
    pub mode: crate::profile::ProxyMode,
    /// Take over with mihomo's TUN (needs the service); otherwise the system proxy.
    #[serde(default)]
    pub tun: bool,
    #[serde(default)]
    pub dns: crate::profile::DnsOverride,
    /// DIRECT traffic goes through VeNet's bonding.
    #[serde(default = "default_true")]
    pub bond_direct: bool,
    /// Connections to proxy nodes go through VeNet's bonding too.
    #[serde(default)]
    pub bond_nodes: bool,
    /// Controller secret (generated on first use).
    #[serde(default)]
    pub secret: String,
    #[serde(default)]
    pub profiles: Vec<ProfileEntry>,
    /// Id of the subscription in use; `None` = no profile (everything DIRECT).
    #[serde(default)]
    pub active: Option<String>,
}

fn default_kernel_port() -> u16 {
    7890
}

impl Default for KernelConfig {
    fn default() -> Self {
        Self {
            mixed_port: default_kernel_port(),
            allow_lan: false,
            mode: Default::default(),
            tun: false,
            dns: Default::default(),
            bond_direct: true,
            bond_nodes: false,
            secret: String::new(),
            profiles: Vec::new(),
            active: None,
        }
    }
}

/// One subscription (remote URL) or imported profile.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ProfileEntry {
    pub id: String,
    pub name: String,
    /// Subscription URL; `None` for a profile imported as text.
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub updated_ms: u64,
    /// From the `subscription-userinfo` header, when the provider sends it.
    #[serde(default)]
    pub usage: Option<SubscriptionUsage>,
    /// Auto-update interval in hours (0 = manual only).
    #[serde(default = "default_update_hours")]
    pub update_hours: u32,
    /// The user's rule edits for this subscription (kept across updates).
    #[serde(default, skip_serializing_if = "crate::enhance::RuleEdits::is_empty")]
    pub rules: crate::enhance::RuleEdits,
}

fn default_update_hours() -> u32 {
    24
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct SubscriptionUsage {
    pub upload: u64,
    pub download: u64,
    pub total: u64,
    /// Unix seconds; 0 = no expiry.
    pub expire: u64,
}
