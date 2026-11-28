//! The set of usable exits (registered, connected adapters with an IPv4
//! address), round-robin scheduling (PROJECT_PLAN §5.4, M1) and per-exit
//! traffic counters.

use std::collections::HashMap;
use std::net::{Ipv4Addr, Ipv6Addr};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use venet_common::api::{OutboundRate, StatsSnapshot};

use crate::config::RegisteredAdapter;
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
}

pub struct OutboundSet {
    current: RwLock<Arc<Vec<Arc<Outbound>>>>,
    /// Counters survive re-binding (re-plug, address change), keyed by registration id.
    counters: Mutex<HashMap<String, Arc<Counters>>>,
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
        }
    }

    pub fn snapshot(&self) -> Arc<Vec<Arc<Outbound>>> {
        self.current
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }

    /// Round-robin: every exit once, starting from the next one in turn.
    /// Later entries are the failover order for this connection.
    pub fn pick_order(&self) -> Vec<Arc<Outbound>> {
        let list = self.snapshot();
        if list.is_empty() {
            return Vec::new();
        }
        let start = self.rr.fetch_add(1, Ordering::Relaxed) % list.len();
        (0..list.len())
            .map(|i| list[(start + i) % list.len()].clone())
            .collect()
    }

    /// Rates since the previous call (called once per second by the stats task).
    pub fn sample(&self) -> StatsSnapshot {
        let available: HashMap<String, String> = self
            .snapshot()
            .iter()
            .map(|o| (o.id.clone(), o.name.clone()))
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
                name: available.get(&id).cloned().unwrap_or_else(|| {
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
