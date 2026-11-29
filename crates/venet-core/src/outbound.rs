//! The set of usable exits (registered, connected adapters with an IPv4
//! address), round-robin scheduling (PROJECT_PLAN §5.4, M1), per-exit
//! traffic counters and health.
//!
//! Health: every exit is probed periodically (TCP handshake bound to the
//! adapter, see [`dialer::probe`]) and again soon after a connection through
//! it times out or its DNS fails. Exits that fail the probe go to the end of
//! the failover order, so new connections start on working exits and only
//! fall back to a failing one when every working exit has failed too.

use std::collections::HashMap;
use std::net::{Ipv4Addr, Ipv6Addr};
use std::net::IpAddr;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use tokio::sync::Notify;

use venet_common::api::{OutboundRate, StatsSnapshot};

use crate::config::RegisteredAdapter;
use crate::dialer;
use crate::netif::classify::{self, AdapterKind};
use crate::netif::discover::AdapterInfo;

/// Id of the pseudo-exit used when no registered adapter is available.
pub const DIRECT_ID: &str = "direct";

#[derive(Debug, Default)]
pub struct Counters {
    pub up: AtomicU64,
    pub down: AtomicU64,
    pub active: AtomicU64,
}

/// Minimum gap between two probes of one exit triggered by failed connections.
const SUSPECT_GAP: Duration = Duration::from_secs(3);

/// Reachability of one exit, kept across re-binding like [`Counters`].
#[derive(Debug, Default)]
pub struct Health {
    /// The last probe failed (and no connection has succeeded since).
    down: AtomicBool,
    probing: AtomicBool,
    last_probe_ms: AtomicU64,
}

impl Health {
    pub fn is_up(&self) -> bool {
        !self.down.load(Ordering::Relaxed)
    }
}

/// One usable exit.
#[derive(Debug)]
pub struct Outbound {
    pub id: String,
    pub name: String,
    /// Picked automatically (no registered adapter available).
    pub auto: bool,
    pub if_index: u32,
    pub ipv6_if_index: u32,
    pub v4: Ipv4Addr,
    pub v6: Option<Ipv6Addr>,
    /// The adapter's own IPv4 DNS servers ("resolve on the line you connect on").
    pub dns_v4: Vec<Ipv4Addr>,
    pub counters: Arc<Counters>,
    pub health: Arc<Health>,
}

impl Outbound {
    fn set_health(&self, ok: bool, detail: &str) {
        let was_down = self.health.down.swap(!ok, Ordering::Relaxed);
        if was_down && ok {
            tracing::info!("出口 {} 恢复可用（{detail}）", self.name);
        } else if !was_down && !ok {
            tracing::warn!("出口 {} 无法出网（{detail}），新连接优先使用其他出口", self.name);
        }
    }
}

pub struct OutboundSet {
    current: RwLock<Arc<Vec<Arc<Outbound>>>>,
    /// Counters survive re-binding (re-plug, address change), keyed by registration id.
    counters: Mutex<HashMap<String, Arc<Counters>>>,
    health: Mutex<HashMap<String, Arc<Health>>>,
    /// Signalled when the exit list changes, so new exits are probed at once.
    changed: Notify,
    rr: AtomicUsize,
    sampler: Mutex<Sampler>,
}

struct Sampler {
    at: Instant,
    last: HashMap<String, (u64, u64)>,
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

impl OutboundSet {
    pub fn new() -> Self {
        Self {
            current: RwLock::new(Arc::new(Vec::new())),
            counters: Mutex::new(HashMap::new()),
            health: Mutex::new(HashMap::new()),
            changed: Notify::new(),
            rr: AtomicUsize::new(0),
            sampler: Mutex::new(Sampler {
                at: Instant::now(),
                last: HashMap::new(),
            }),
        }
    }

    pub fn counters_for(&self, id: &str) -> Arc<Counters> {
        let mut map = self.counters.lock().unwrap_or_else(|p| p.into_inner());
        map.entry(id.to_string()).or_default().clone()
    }

    fn make(&self, id: String, a: &AdapterInfo, auto: bool) -> Option<Arc<Outbound>> {
        if !a.up {
            return None;
        }
        let v4 = a.usable_ipv4().next()?;
        let v6 = a.ipv6.iter().find_map(|x| match x.addr {
            std::net::IpAddr::V6(v6) => Some(v6),
            _ => None,
        });
        let dns_v4 = a
            .dns
            .iter()
            .filter_map(|ip| match ip {
                std::net::IpAddr::V4(v4) if !v4.is_unspecified() => Some(*v4),
                _ => None,
            })
            .collect();
        let counters = self.counters_for(&id);
        let health = {
            let mut map = self.health.lock().unwrap_or_else(|p| p.into_inner());
            map.entry(id.clone()).or_default().clone()
        };
        Some(Arc::new(Outbound {
            id,
            name: a.name.clone(),
            auto,
            if_index: a.if_index,
            ipv6_if_index: a.ipv6_if_index,
            v4,
            v6,
            dns_v4,
            counters,
            health,
        }))
    }

    /// Rebuilds the exit list.
    ///
    /// Registered + enabled + connected adapters are used when there are any.
    /// Otherwise (nothing registered, or all offline/disabled) every connected
    /// physical WLAN / Ethernet adapter is used automatically, so traffic still
    /// leaves through a real adapter instead of the system default route
    /// (which may be a proxy TUN that hands it straight back).
    pub fn update(&self, bound: &[(RegisteredAdapter, AdapterInfo)], all: &[AdapterInfo]) {
        let mut next: Vec<Arc<Outbound>> = bound
            .iter()
            .filter(|(reg, _)| reg.enabled)
            .filter_map(|(reg, a)| self.make(reg.id.clone(), a, false))
            .collect();
        if next.is_empty() {
            next = all
                .iter()
                .filter(|a| {
                    let v = classify::classify(a);
                    v.recommended && matches!(v.kind, AdapterKind::Wlan | AdapterKind::Ethernet)
                })
                .filter_map(|a| self.make(format!("auto:{}", a.guid), a, true))
                .collect();
        }

        let mut cur = self.current.write().unwrap_or_else(|p| p.into_inner());
        let changed = cur.len() != next.len()
            || cur
                .iter()
                .zip(&next)
                .any(|(a, b)| a.id != b.id || a.if_index != b.if_index || a.v4 != b.v4);
        if changed {
            let names: Vec<String> = next
                .iter()
                .map(|o| format!("{}({}{})", o.name, o.v4, if o.auto { "，自动" } else { "" }))
                .collect();
            if names.is_empty() {
                tracing::warn!("没有可用的出口网卡，新连接将走系统默认路由");
            } else {
                tracing::info!("可用出口：{}", names.join("、"));
            }
            *cur = Arc::new(next);
            self.changed.notify_one();
        }
    }

    pub fn snapshot(&self) -> Arc<Vec<Arc<Outbound>>> {
        self.current
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }

    /// Every exit once: working exits round-robin, starting from the next one
    /// in turn, then exits whose last probe failed. Later entries are the
    /// failover order for this connection.
    pub fn pick_order(&self) -> Vec<Arc<Outbound>> {
        let list = self.snapshot();
        let (up, down): (Vec<_>, Vec<_>) = list.iter().cloned().partition(|o| o.health.is_up());
        let turn = self.rr.fetch_add(1, Ordering::Relaxed);
        let mut order = rotate(up, turn);
        order.extend(rotate(down, turn));
        order
    }

    /// Whether some exit currently passes its probe.
    pub fn any_up(&self) -> bool {
        self.snapshot().iter().any(|o| o.health.is_up())
    }

    /// Waits until the exit list changes.
    pub async fn changed(&self) {
        self.changed.notified().await
    }

    /// Probes one exit (skipped while a probe of it is already running).
    async fn probe_one(&self, ob: &Outbound) {
        if ob.health.probing.swap(true, Ordering::AcqRel) {
            return;
        }
        let r = dialer::probe(IpAddr::V4(ob.v4), ob.if_index).await;
        ob.health.last_probe_ms.store(now_ms(), Ordering::Relaxed);
        let detail = match (&r.target, &r.error) {
            (Some(t), _) => format!("{t} 可达"),
            (None, Some(e)) => e.clone(),
            (None, None) => "探测失败".into(),
        };
        ob.set_health(r.ok, &detail);
        ob.health.probing.store(false, Ordering::Release);
    }

    /// Probes every exit concurrently.
    pub async fn probe_all(self: &Arc<Self>) {
        let tasks: Vec<_> = self
            .snapshot()
            .iter()
            .cloned()
            .map(|ob| {
                let set = self.clone();
                tokio::spawn(async move { set.probe_one(&ob).await })
            })
            .collect();
        for t in tasks {
            let _ = t.await;
        }
    }

    /// A connection through `ob` timed out or its DNS failed: re-probe soon.
    pub fn suspect(self: &Arc<Self>, ob: &Arc<Outbound>) {
        let last = ob.health.last_probe_ms.load(Ordering::Relaxed);
        if now_ms().saturating_sub(last) < SUSPECT_GAP.as_millis() as u64 {
            return;
        }
        let set = self.clone();
        let ob = ob.clone();
        tokio::spawn(async move { set.probe_one(&ob).await });
    }

    /// A connection through `ob` succeeded, so it reaches the Internet.
    pub fn confirm(&self, ob: &Outbound) {
        if !ob.health.is_up() {
            ob.set_health(true, "连接成功");
        }
    }

    /// Rates since the previous call (called once per second by the stats task).
    pub fn sample(&self) -> StatsSnapshot {
        let available: HashMap<String, (String, bool)> = self
            .snapshot()
            .iter()
            .map(|o| (o.id.clone(), (o.name.clone(), o.health.is_up())))
            .collect();
        let counters: Vec<(String, Arc<Counters>)> = {
            let map = self.counters.lock().unwrap_or_else(|p| p.into_inner());
            map.iter().map(|(k, v)| (k.clone(), v.clone())).collect()
        };
        let mut s = self.sampler.lock().unwrap_or_else(|p| p.into_inner());
        let secs = s.at.elapsed().as_secs_f64().max(0.001);
        s.at = Instant::now();

        let mut snap = StatsSnapshot {
            ts_ms: now_ms(),
            ..Default::default()
        };
        for (id, c) in counters {
            let up = c.up.load(Ordering::Relaxed);
            let down = c.down.load(Ordering::Relaxed);
            let active = c.active.load(Ordering::Relaxed);
            let (lu, ld) = s.last.insert(id.clone(), (up, down)).unwrap_or((up, down));
            let is_available = available.contains_key(&id);
            // Hide exits that are gone and idle (e.g. unregistered).
            if !is_available && active == 0 && id != DIRECT_ID && up == lu && down == ld {
                continue;
            }
            if id == DIRECT_ID && active == 0 && up == 0 && down == 0 {
                continue;
            }
            let rate = OutboundRate {
                healthy: available.get(&id).is_none_or(|(_, up)| *up),
                name: available.get(&id).map(|(n, _)| n.clone()).unwrap_or_else(|| {
                    if id == DIRECT_ID {
                        "系统默认路由".into()
                    } else {
                        id.clone()
                    }
                }),
                id,
                up_bps: ((up - lu) as f64 * 8.0 / secs) as u64,
                down_bps: ((down - ld) as f64 * 8.0 / secs) as u64,
                up_total: up,
                down_total: down,
                active,
                available: is_available,
            };
            snap.up_bps += rate.up_bps;
            snap.down_bps += rate.down_bps;
            snap.active += rate.active;
            snap.outbounds.push(rate);
        }
        snap.outbounds.sort_by(|a, b| a.name.cmp(&b.name));
        snap
    }
}

fn rotate(list: Vec<Arc<Outbound>>, turn: usize) -> Vec<Arc<Outbound>> {
    if list.is_empty() {
        return list;
    }
    let start = turn % list.len();
    (0..list.len()).map(|i| list[(start + i) % list.len()].clone()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn exit(set: &OutboundSet, id: &str, up: bool) -> Arc<Outbound> {
        let health: Arc<Health> = Arc::default();
        health.down.store(!up, Ordering::Relaxed);
        Arc::new(Outbound {
            id: id.into(),
            name: id.into(),
            auto: false,
            if_index: 1,
            ipv6_if_index: 1,
            v4: Ipv4Addr::LOCALHOST,
            v6: None,
            dns_v4: Vec::new(),
            counters: set.counters_for(id),
            health,
        })
    }

    fn ids(order: &[Arc<Outbound>]) -> Vec<&str> {
        order.iter().map(|o| o.id.as_str()).collect()
    }

    #[test]
    fn failing_exits_go_last() {
        let set = OutboundSet::new();
        let list = vec![exit(&set, "a", false), exit(&set, "b", true), exit(&set, "c", false)];
        *set.current.write().unwrap() = Arc::new(list);
        for _ in 0..4 {
            let order = set.pick_order();
            assert_eq!(order.len(), 3);
            assert_eq!(order[0].id, "b", "{:?}", ids(&order));
        }
        assert!(set.any_up());
    }

    #[test]
    fn working_exits_share_round_robin() {
        let set = OutboundSet::new();
        let list = vec![exit(&set, "a", true), exit(&set, "b", false), exit(&set, "c", true)];
        *set.current.write().unwrap() = Arc::new(list);
        let firsts: Vec<String> = (0..4).map(|_| set.pick_order()[0].id.clone()).collect();
        assert_eq!(firsts, ["a", "c", "a", "c"]);
        assert_eq!(ids(&set.pick_order())[2], "b");
    }

    #[test]
    fn all_failing_still_tried() {
        let set = OutboundSet::new();
        let list = vec![exit(&set, "a", false), exit(&set, "b", false)];
        *set.current.write().unwrap() = Arc::new(list);
        assert_eq!(set.pick_order().len(), 2);
        assert!(!set.any_up());
        set.confirm(&set.snapshot()[0]);
        assert!(set.any_up());
    }
}
