//! Adapter registry: manual registration / unregistration, metric management
//! with restore, and re-identification of re-plugged adapters.
//!
//! Permissions: listing and probing need none. Changing or restoring a metric
//! needs administrator rights (the service has them as SYSTEM).

use std::collections::HashSet;
use std::net::{IpAddr, Ipv4Addr};
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context as _, anyhow, bail};
use serde::Serialize;
use venet_common::errcode::{self, Coded};

use crate::config::{CoreConfig, MetricChange, RegisteredAdapter};
use crate::netif::classify::{self, AdapterKind, Verdict};
use crate::netif::discover::{self, AdapterInfo, IfAddr};
use crate::netif::metric::{self, Family, MetricError, MetricState};

pub const DEFAULT_TARGET_METRIC: u32 = 500;
/// Destination used to ask the routing table which interface is the default exit.
const DEFAULT_ROUTE_PROBE: Ipv4Addr = Ipv4Addr::new(223, 5, 5, 5);

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

// ---------------------------------------------------------------- views ----

#[derive(Debug, Clone, Serialize)]
pub struct AdapterEntry {
    #[serde(flatten)]
    pub info: AdapterInfo,
    #[serde(flatten)]
    pub verdict: Verdict,
    /// Registration bound to this interface, if any.
    pub registered_id: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct BoundInterface {
    pub guid: String,
    pub name: String,
    pub if_index: u32,
    pub up: bool,
    pub ipv4: Vec<IfAddr>,
    pub metric_v4: Option<MetricState>,
}

#[derive(Debug, Clone, Serialize)]
pub struct RegisteredEntry {
    #[serde(flatten)]
    pub reg: RegisteredAdapter,
    /// The interface currently bound to this registration (absent = offline / unplugged).
    pub current: Option<BoundInterface>,
}

#[derive(Debug, Clone, Serialize)]
pub struct DefaultRoute {
    pub if_index: u32,
    pub name: Option<String>,
    pub registered: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct AdaptersView {
    pub adapters: Vec<AdapterEntry>,
    pub registered: Vec<RegisteredEntry>,
    pub pending_restores: Vec<MetricChange>,
    pub default_route: Option<DefaultRoute>,
    pub can_change_metric: bool,
    pub scanned_at_ms: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct ActionResult {
    pub ok: bool,
    pub message: String,
    pub details: Vec<String>,
}

// -------------------------------------------------------------- manager ----

pub struct AdapterManager {
    path: PathBuf,
    config: Mutex<CoreConfig>,
    elevated: bool,
}

/// Index of the registration bound to each adapter GUID.
fn bindings(cfg: &CoreConfig, adapters: &[AdapterInfo]) -> Vec<Option<usize>> {
    cfg.adapters
        .iter()
        .map(|reg| {
            adapters.iter().position(|a| {
                reg.known_guids
                    .iter()
                    .any(|g| g.eq_ignore_ascii_case(&a.guid))
            })
        })
        .collect()
}

fn families_of(a: &AdapterInfo) -> Vec<Family> {
    let mut f = Vec::new();
    if a.metric_v4.is_some() {
        f.push(Family::V4);
    }
    if a.metric_v6.is_some() {
        f.push(Family::V6);
    }
    f
}

/// Raises the metric of `a` to `reg.target_metric` for each IP family, recording
/// the original value once per (interface, family).
fn apply_metric(
    reg: &mut RegisteredAdapter,
    a: &AdapterInfo,
    details: &mut Vec<String>,
) -> Result<(), MetricError> {
    for family in families_of(a) {
        if reg
            .metric_changes
            .iter()
            .any(|c| c.guid.eq_ignore_ascii_case(&a.guid) && c.family == family)
        {
            continue;
        }
        let original = match metric::get(a.luid(), family) {
            Ok(m) => m,
            Err(MetricError::NotFound(_)) => continue,
            Err(e) => return Err(e),
        };
        let target = MetricState {
            metric: reg.target_metric,
            automatic: false,
        };
        metric::set(a.luid(), family, target)?;
        reg.metric_changes.push(MetricChange {
            guid: a.guid.clone(),
            name: a.name.clone(),
            family,
            original,
            applied: reg.target_metric,
        });
        details.push(format!(
            "{} {} 跃点数：{} → {}",
            a.name,
            family.label(),
            original,
            reg.target_metric
        ));
    }
    Ok(())
}

/// Restores one recorded change. `Ok(false)` when the interface is not present.
fn restore_change(c: &MetricChange, adapters: &[AdapterInfo]) -> Result<bool, MetricError> {
    let Some(a) = adapters
        .iter()
        .find(|a| a.guid.eq_ignore_ascii_case(&c.guid))
    else {
        return Ok(false);
    };
    match metric::set(a.luid(), c.family, c.original) {
        Ok(()) => Ok(true),
        // The family was disabled meanwhile: nothing left to restore.
        Err(MetricError::NotFound(_)) => Ok(true),
        Err(e) => Err(e),
    }
}

impl AdapterManager {
    pub fn load() -> anyhow::Result<Self> {
        let path = venet_common::paths::config_file();
        let config = CoreConfig::load(&path)?;
        Ok(Self {
            path,
            config: Mutex::new(config),
            elevated: venet_common::security::is_elevated(),
        })
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, CoreConfig> {
        self.config.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn save(&self, cfg: &CoreConfig) -> anyhow::Result<()> {
        cfg.save(&self.path)
            .context(Coded::new(errcode::A_CONFIG_IO, "保存配置文件失败"))
    }

    /// Registrations paired with the interface each is currently bound to.
    pub fn bound(&self, adapters: &[AdapterInfo]) -> Vec<(RegisteredAdapter, AdapterInfo)> {
        let cfg = self.lock();
        bindings(&cfg, adapters)
            .into_iter()
            .zip(&cfg.adapters)
            .filter_map(|(b, reg)| b.map(|j| (reg.clone(), adapters[j].clone())))
            .collect()
    }

    pub fn config(&self) -> CoreConfig {
        self.lock().clone()
    }

    /// Applies `f` to the config and saves it.
    pub fn update_config(&self, f: impl FnOnce(&mut CoreConfig)) -> anyhow::Result<CoreConfig> {
        let mut cfg = self.lock();
        f(&mut cfg);
        self.save(&cfg)?;
        Ok(cfg.clone())
    }

    /// Enables or disables a registration (it stays registered either way).
    pub fn set_enabled(&self, id: &str, enabled: bool) -> anyhow::Result<ActionResult> {
        let mut cfg = self.lock();
        let reg = cfg
            .adapters
            .iter_mut()
            .find(|r| r.id == id)
            .ok_or_else(|| Coded::new(errcode::A_REG_NOT_FOUND, format!("找不到注册项 {id}")))?;
        reg.enabled = enabled;
        let name = reg.display_name.clone();
        self.save(&cfg)?;
        tracing::info!(name = %name, enabled, "已{}网卡", if enabled { "启用" } else { "停用" });
        Ok(ActionResult {
            ok: true,
            message: format!("已{} {name}", if enabled { "启用" } else { "停用" }),
            details: Vec::new(),
        })
    }

    /// Re-identifies registrations, applies pending metric changes and retries
    /// pending restores. Called periodically and before every view.
    pub fn reconcile(&self) -> anyhow::Result<Vec<AdapterInfo>> {
        let adapters =
            discover::list().context(Coded::new(errcode::A_ENUM_ADAPTERS, "枚举网卡失败"))?;
        let mut cfg = self.lock();
        let mut changed = false;

        // Pass 1: bindings by known GUID.
        let bound = bindings(&cfg, &adapters);
        let mut claimed: HashSet<usize> = bound.iter().flatten().copied().collect();

        // Pass 2: a USB tether that came back as a new interface.
        for (i, reg) in cfg.adapters.iter_mut().enumerate() {
            if bound[i].is_some() || reg.kind != AdapterKind::UsbTether {
                continue;
            }
            let want = classify::normalize_description(&reg.description);
            let candidates: Vec<usize> = adapters
                .iter()
                .enumerate()
                .filter(|(j, a)| {
                    !claimed.contains(j)
                        && classify::kind_of(a) == AdapterKind::UsbTether
                        && classify::normalize_description(&a.description) == want
                })
                .map(|(j, _)| j)
                .collect();
            if let [j] = candidates[..] {
                let a = &adapters[j];
                tracing::info!(id = %reg.id, guid = %a.guid, name = %a.name, "已重新识别注册网卡（新接口）");
                reg.known_guids.push(a.guid.clone());
                claimed.insert(j);
                changed = true;
            }
        }

        // Pass 3: metric for bound interfaces that have not been adjusted yet.
        if self.elevated {
            let bound = bindings(&cfg, &adapters);
            for (i, reg) in cfg.adapters.iter_mut().enumerate() {
                let Some(j) = bound[i] else { continue };
                if !reg.manage_metric {
                    continue;
                }
                let before = reg.metric_changes.len();
                let mut details = Vec::new();
                if let Err(e) = apply_metric(reg, &adapters[j], &mut details) {
                    tracing::warn!(id = %reg.id, "设置跃点数失败：{e}");
                }
                for d in details {
                    tracing::info!("{d}");
                }
                changed |= reg.metric_changes.len() != before;
            }

            // Pass 4: restores that waited for an interface to come back.
            let mut kept = Vec::new();
            for c in std::mem::take(&mut cfg.pending_restores) {
                match restore_change(&c, &adapters) {
                    Ok(true) => {
                        tracing::info!(
                            "已恢复 {} {} 跃点数为 {}",
                            c.name,
                            c.family.label(),
                            c.original
                        );
                        changed = true;
                    }
                    Ok(false) => kept.push(c),
                    Err(e) => {
                        tracing::warn!("恢复 {} 跃点数失败：{e}", c.name);
                        kept.push(c);
                    }
                }
            }
            cfg.pending_restores = kept;
        }

        if changed {
            self.save(&cfg)?;
        }
        Ok(adapters)
    }

    pub fn view(&self) -> anyhow::Result<AdaptersView> {
        let adapters = self.reconcile()?;
        let cfg = self.lock();
        let bound = bindings(&cfg, &adapters);

        let entries = adapters
            .iter()
            .enumerate()
            .map(|(j, a)| AdapterEntry {
                info: a.clone(),
                verdict: classify::classify(a),
                registered_id: bound
                    .iter()
                    .position(|b| *b == Some(j))
                    .map(|i| cfg.adapters[i].id.clone()),
            })
            .collect();

        let registered = cfg
            .adapters
            .iter()
            .zip(&bound)
            .map(|(reg, b)| RegisteredEntry {
                reg: reg.clone(),
                current: b.map(|j| {
                    let a = &adapters[j];
                    BoundInterface {
                        guid: a.guid.clone(),
                        name: a.name.clone(),
                        if_index: a.if_index,
                        up: a.up,
                        ipv4: a.ipv4.clone(),
                        metric_v4: a.metric_v4,
                    }
                }),
            })
            .collect();

        let default_route = discover::best_interface_v4(DEFAULT_ROUTE_PROBE).map(|idx| {
            let pos = adapters.iter().position(|a| a.if_index == idx);
            DefaultRoute {
                if_index: idx,
                name: pos.map(|j| adapters[j].name.clone()),
                registered: pos.is_some_and(|j| bound.contains(&Some(j))),
            }
        });

        Ok(AdaptersView {
            adapters: entries,
            registered,
            pending_restores: cfg.pending_restores.clone(),
            default_route,
            can_change_metric: self.elevated,
            scanned_at_ms: now_ms(),
        })
    }

    pub fn register(
        &self,
        guid: &str,
        manage_metric: bool,
        target_metric: Option<u32>,
    ) -> anyhow::Result<ActionResult> {
        let adapters =
            discover::list().context(Coded::new(errcode::A_ENUM_ADAPTERS, "枚举网卡失败"))?;
        let a = adapters
            .iter()
            .find(|a| a.guid.eq_ignore_ascii_case(guid))
            .ok_or_else(|| {
                Coded::new(
                    errcode::A_ADAPTER_NOT_FOUND,
                    format!("找不到网卡 {guid}（可能已断开）"),
                )
            })?;
        let verdict = classify::classify(a);
        if let Some(reason) = verdict.block_reason {
            bail!(Coded::new(
                errcode::A_ADAPTER_BLOCKED,
                format!("不能注册 {}：{reason}", a.name)
            ));
        }
        let target_metric = target_metric.unwrap_or(DEFAULT_TARGET_METRIC);
        if !(1..=9999).contains(&target_metric) {
            bail!(Coded::new(
                errcode::A_METRIC_RANGE,
                "跃点数需在 1–9999 之间"
            ));
        }
        if manage_metric && !self.elevated {
            bail!(Coded::new(
                errcode::A_NOT_ELEVATED,
                "当前内核没有管理员权限，无法修改跃点数。请安装并使用 VeNet 服务，或取消“调高跃点数”"
            ));
        }

        let mut cfg = self.lock();
        let bound = bindings(&cfg, &adapters);
        let j = adapters
            .iter()
            .position(|x| x.guid == a.guid)
            .unwrap_or_default();
        if let Some(i) = bound.iter().position(|b| *b == Some(j)) {
            bail!(Coded::new(
                errcode::A_ALREADY_REGISTERED,
                format!("{} 已经注册过了", cfg.adapters[i].display_name)
            ));
        }

        let mut buf = [0u8; 4];
        getrandom::fill(&mut buf).map_err(|e| anyhow!("生成 ID 失败：{e}"))?;
        let mut reg = RegisteredAdapter {
            id: format!(
                "a{}",
                buf.iter().map(|b| format!("{b:02x}")).collect::<String>()
            ),
            display_name: a.name.clone(),
            description: a.description.clone(),
            kind: verdict.kind,
            known_guids: vec![a.guid.clone()],
            manage_metric,
            target_metric,
            registered_at_ms: now_ms(),
            enabled: true,
            metric_changes: Vec::new(),
        };
        let mut details = Vec::new();
        if manage_metric {
            // Roll back partial changes if one family fails.
            if let Err(e) = apply_metric(&mut reg, a, &mut details) {
                for c in &reg.metric_changes {
                    let _ = restore_change(c, &adapters);
                }
                bail!(Coded::new(
                    errcode::A_METRIC_APPLY,
                    format!("调整 {} 的跃点数失败：{e}", a.name)
                ));
            }
        }
        let name = reg.display_name.clone();
        cfg.adapters.push(reg);
        self.save(&cfg)?;
        tracing::info!(name = %name, guid = %a.guid, manage_metric, "已注册网卡");
        Ok(ActionResult {
            ok: true,
            message: format!("已注册 {name}"),
            details,
        })
    }

    pub fn unregister(&self, id: &str) -> anyhow::Result<ActionResult> {
        let adapters =
            discover::list().context(Coded::new(errcode::A_ENUM_ADAPTERS, "枚举网卡失败"))?;
        let mut cfg = self.lock();
        let idx = cfg
            .adapters
            .iter()
            .position(|r| r.id == id)
            .ok_or_else(|| Coded::new(errcode::A_REG_NOT_FOUND, format!("找不到注册项 {id}")))?;
        if !cfg.adapters[idx].metric_changes.is_empty() && !self.elevated {
            bail!(Coded::new(
                errcode::A_NOT_ELEVATED,
                "当前内核没有管理员权限，无法恢复跃点数，因此不能取消注册。请通过 VeNet 服务操作"
            ));
        }

        let mut details = Vec::new();
        let mut pending = Vec::new();
        for c in &cfg.adapters[idx].metric_changes {
            match restore_change(c, &adapters) {
                Ok(true) => details.push(format!(
                    "{} {} 跃点数已恢复为 {}",
                    c.name,
                    c.family.label(),
                    c.original
                )),
                Ok(false) => {
                    details.push(format!(
                        "{} 当前不在线，{} 跃点数将在它下次连接时恢复为 {}",
                        c.name,
                        c.family.label(),
                        c.original
                    ));
                    pending.push(c.clone());
                }
                // Keep the registration intact so nothing is lost; the user can retry.
                Err(e) => bail!(Coded::new(
                    errcode::A_METRIC_RESTORE,
                    format!("恢复 {} 的跃点数失败：{e}", c.name)
                )),
            }
        }
        let reg = cfg.adapters.remove(idx);
        cfg.pending_restores.extend(pending);
        self.save(&cfg)?;
        tracing::info!(name = %reg.display_name, "已取消注册网卡");
        Ok(ActionResult {
            ok: true,
            message: format!("已取消注册 {}", reg.display_name),
            details,
        })
    }
}

/// Used by `venet-core uninstall` (elevated, after the service has stopped):
/// unregisters every adapter and restores every metric VeNet changed.
/// Returns human-readable lines for the result message.
pub fn release_all_for_uninstall() -> anyhow::Result<Vec<String>> {
    let path = venet_common::paths::config_file();
    let mut cfg = CoreConfig::load(&path)?;
    let changes: Vec<MetricChange> = cfg
        .adapters
        .iter()
        .flat_map(|r| r.metric_changes.iter().cloned())
        .chain(cfg.pending_restores.iter().cloned())
        .collect();
    let count = cfg.adapters.len();
    let mut lines = Vec::new();

    // System proxy left behind by a core that did not shut down cleanly.
    if let Some(b) = cfg.sysproxy_backup.take() {
        match crate::sysproxy::is_ours(&b) {
            Ok(true) => match crate::sysproxy::restore(&b) {
                Ok(()) => lines.push("已恢复原来的系统代理设置".to_string()),
                Err(e) => lines.push(format!("恢复系统代理失败：{e:#}")),
            },
            Ok(false) => lines.push("系统代理已被其他程序修改，未改动".to_string()),
            Err(e) => lines.push(format!("读取系统代理设置失败：{e:#}")),
        }
    }
    cfg.takeover = false;
    // VeNet's virtual adapter is gone with the stopped service; remove the
    // Wintun driver too unless other programs still use it.
    if std::mem::take(&mut cfg.vnic_installed) {
        match crate::vnic::uninstall_driver_standalone() {
            Ok(line) => lines.push(line),
            Err(e) => lines.push(format!("删除 Wintun 驱动失败：{e:#}")),
        }
    }
    // Clash Verge's original global script.
    match crate::clash_script::verge_release(&mut cfg) {
        Ok(Some(line)) => lines.push(line),
        Ok(None) => {}
        Err(e) => lines.push(format!("还原 Clash Verge 全局扩展脚本失败：{e:#}")),
    }

    if count == 0 && changes.is_empty() {
        cfg.save(&path)?;
        return Ok(lines);
    }

    let adapters =
        discover::list().context(Coded::new(errcode::A_ENUM_ADAPTERS, "枚举网卡失败"))?;
    let mut unrestored = Vec::new();
    for c in changes {
        match restore_change(&c, &adapters) {
            Ok(true) => lines.push(format!(
                "{} {} 跃点数已恢复为 {}",
                c.name,
                c.family.label(),
                c.original
            )),
            Ok(false) => {
                lines.push(format!(
                    "{} 不在线，未能恢复 {} 跃点数（原值 {}），可在它连接后手动设置",
                    c.name,
                    c.family.label(),
                    c.original
                ));
                unrestored.push(c);
            }
            Err(e) => {
                lines.push(format!("恢复 {} 跃点数失败：{e}", c.name));
                unrestored.push(c);
            }
        }
    }
    if count > 0 {
        lines.push(format!("已取消注册 {count} 张网卡"));
    }
    cfg.adapters.clear();
    // Keep what could not be restored, so a reinstall can still finish the job.
    cfg.pending_restores = unrestored;
    cfg.save(&path)?;
    Ok(lines)
}

/// First usable IPv4 of an adapter, for probing.
pub fn probe_address(a: &AdapterInfo) -> Option<IpAddr> {
    a.usable_ipv4().next().map(IpAddr::V4)
}
