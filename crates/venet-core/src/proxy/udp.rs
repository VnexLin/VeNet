//! SOCKS5 UDP ASSOCIATE relay.
//!
//! Every destination ("flow" = client address + target, i.e. one 5-tuple)
//! gets its own UDP socket bound to the exit chosen when the flow starts, and
//! sticks to it for its lifetime, so QUIC / games / voice keep one path.
//! Exception: when the exit fails its reachability probe while another exit
//! works, the flow is closed and the next datagram reopens it elsewhere.
//! The association ends when the client closes the TCP control connection.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use tokio::io::AsyncReadExt;
use tokio::net::{TcpStream, UdpSocket};
use tokio::task::JoinHandle;

use super::{ProxyCtx, Target, bypass, socks5};
use crate::conntrack::{ConnGuard, ConnInfo, ConnTable, now_ms};
use crate::dialer::pin_to_interface;
use crate::outbound::{Counters, DIRECT_ID, Health};

const FLOW_IDLE: Duration = Duration::from_secs(60);
const MAX_FLOWS: usize = 512;
const MAX_DATAGRAM: usize = 65_535;

struct Flow<'a> {
    sock: Arc<UdpSocket>,
    remote: SocketAddr,
    last: Instant,
    task: JoinHandle<()>,
    counters: Arc<Counters>,
    /// `None` for flows on the system route.
    health: Option<Arc<Health>>,
    guard: ConnGuard<'a>,
}

impl Drop for Flow<'_> {
    fn drop(&mut self) {
        self.task.abort();
        self.counters.active.fetch_sub(1, Ordering::Relaxed);
    }
}

fn is_conn_reset(e: &std::io::Error) -> bool {
    // Windows reports ICMP "port unreachable" from an earlier send as
    // WSAECONNRESET on the next receive; it is not fatal for UDP.
    e.kind() == std::io::ErrorKind::ConnectionReset
}

async fn bind_unpinned(v6: bool) -> std::io::Result<UdpSocket> {
    let any: IpAddr = if v6 {
        Ipv6Addr::UNSPECIFIED.into()
    } else {
        Ipv4Addr::UNSPECIFIED.into()
    };
    UdpSocket::bind(SocketAddr::new(any, 0)).await
}

/// Chooses the exit for a new flow and opens its socket.
async fn open_socket(
    ctx: &ProxyCtx,
    target: &Target,
) -> Result<(UdpSocket, SocketAddr, String, String, Arc<Counters>, Option<Arc<Health>>), String> {
    let direct = || {
        (
            DIRECT_ID.to_string(),
            "系统默认路由".to_string(),
            ctx.outbounds.counters_for(DIRECT_ID),
        )
    };

    if let Target::Ip(a) = target
        && bypass(a.ip())
    {
        let s = bind_unpinned(a.is_ipv6())
            .await
            .map_err(|e| e.to_string())?;
        let (id, name, c) = direct();
        return Ok((s, *a, id, name, c, None));
    }

    let order = ctx.outbounds.pick_order();
    if order.is_empty() {
        let addr = match target {
            Target::Ip(a) => *a,
            Target::Domain(h, p) => tokio::net::lookup_host((h.as_str(), *p))
                .await
                .map_err(|e| format!("系统 DNS 解析失败：{e}"))?
                .next()
                .ok_or("没有可用地址")?,
        };
        let s = bind_unpinned(addr.is_ipv6())
            .await
            .map_err(|e| e.to_string())?;
        let (id, name, c) = direct();
        return Ok((s, addr, id, name, c, None));
    }

    let mut last = String::from("没有可用出口");
    for ob in order {
        let addr = match target {
            Target::Ip(a) => *a,
            Target::Domain(h, p) => match ctx.resolver.resolve_v4(&ob, h).await {
                Ok(v) => SocketAddr::new(v[0].into(), *p),
                Err(e) => {
                    ctx.outbounds.suspect(&ob);
                    last = format!("经 {} 解析失败：{e}", ob.name);
                    continue;
                }
            },
        };
        let (local, if_index) = match addr {
            SocketAddr::V4(_) => (IpAddr::V4(ob.v4), ob.if_index),
            SocketAddr::V6(_) => match ob.v6 {
                Some(v6) => (IpAddr::V6(v6), ob.ipv6_if_index),
                None => {
                    last = format!("{} 没有 IPv6 地址", ob.name);
                    continue;
                }
            },
        };
        let sock = match UdpSocket::bind(SocketAddr::new(local, 0)).await {
            Ok(s) => s,
            Err(e) => {
                last = format!("{}：{e}", ob.name);
                continue;
            }
        };
        if let Err(e) = pin_to_interface(&sock, addr.is_ipv6(), if_index) {
            last = format!("{}：{e}", ob.name);
            continue;
        }
        return Ok((
            sock,
            addr,
            ob.id.clone(),
            ob.name.clone(),
            ob.counters.clone(),
            Some(ob.health.clone()),
        ));
    }
    Err(last)
}

async fn open_flow<'a>(
    ctx: &ProxyCtx,
    conns: &'a ConnTable,
    assoc: u64,
    target: &Target,
    relay: Arc<UdpSocket>,
    client: SocketAddr,
) -> Result<Flow<'a>, String> {
    let (sock, remote, ob_id, ob_name, counters, health) = open_socket(ctx, target).await?;
    let sock = Arc::new(sock);
    let guard = conns.insert(ConnInfo {
        id: conns.next_id(),
        client,
        target: format!("udp://{target}"),
        remote,
        outbound_id: ob_id,
        outbound_name: ob_name.clone(),
        started_ms: now_ms(),
        up: Default::default(),
        down: Default::default(),
    });
    tracing::info!("#{assoc} UDP {target} → 出口 {ob_name}（{remote}）");
    counters.active.fetch_add(1, Ordering::Relaxed);

    let info = guard.info.clone();
    let c = counters.clone();
    let s = sock.clone();
    let task = tokio::spawn(async move {
        let mut buf = vec![0u8; MAX_DATAGRAM];
        loop {
            let (n, from) = match s.recv_from(&mut buf).await {
                Ok(x) => x,
                Err(e) if is_conn_reset(&e) => continue,
                Err(_) => return,
            };
            let mut pkt = socks5::udp_header(from);
            pkt.extend_from_slice(&buf[..n]);
            if relay.send_to(&pkt, client).await.is_err() {
                return;
            }
            info.down.fetch_add(n as u64, Ordering::Relaxed);
            c.down.fetch_add(n as u64, Ordering::Relaxed);
        }
    });

    Ok(Flow {
        sock,
        remote,
        last: Instant::now(),
        task,
        counters,
        health,
        guard,
    })
}

/// Serves one UDP ASSOCIATE request until the control connection closes.
pub async fn associate(ctx: &ProxyCtx, mut control: TcpStream, peer: SocketAddr, id: u64) {
    let bind_ip = control
        .local_addr()
        .map(|a| a.ip())
        .unwrap_or(Ipv4Addr::LOCALHOST.into());
    let relay = match UdpSocket::bind(SocketAddr::new(bind_ip, 0)).await {
        Ok(s) => Arc::new(s),
        Err(e) => {
            tracing::warn!("#{id} 无法创建 UDP 中继：{e}");
            let _ = socks5::reply(&mut control, socks5::REP_GENERAL_FAILURE, None).await;
            return;
        }
    };
    let bound = relay.local_addr().ok();
    if socks5::reply(&mut control, socks5::REP_SUCCEEDED, bound)
        .await
        .is_err()
    {
        return;
    }
    tracing::debug!("#{id} UDP 关联已建立（客户端 {peer}）");

    let conns = ctx.conns.clone();
    let mut flows: HashMap<String, Flow<'_>> = HashMap::new();
    let mut client: Option<SocketAddr> = None;
    let mut buf = vec![0u8; MAX_DATAGRAM];
    let mut ctl = [0u8; 64];
    let mut sweep = tokio::time::interval(Duration::from_secs(10));
    sweep.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

    loop {
        tokio::select! {
            r = control.read(&mut ctl) => match r {
                Ok(0) | Err(_) => break,
                Ok(_) => {}
            },
            _ = sweep.tick() => {
                let migrate = ctx.outbounds.any_up();
                flows.retain(|_, f| {
                    f.last.elapsed() < FLOW_IDLE
                        && !(migrate && f.health.as_ref().is_some_and(|h| !h.is_up()))
                });
            }
            r = relay.recv_from(&mut buf) => {
                let (n, from) = match r {
                    Ok(x) => x,
                    Err(e) if is_conn_reset(&e) => continue,
                    Err(e) => {
                        tracing::debug!("#{id} UDP 中继接收失败：{e}");
                        break;
                    }
                };
                // Only the client that opened the association may use it.
                if from.ip() != peer.ip() {
                    continue;
                }
                match client {
                    Some(c) if c != from => continue,
                    None => client = Some(from),
                    _ => {}
                }
                let Some((target, off)) = socks5::parse_udp_header(&buf[..n]) else { continue };
                let key = target.to_string();
                if !flows.contains_key(&key) {
                    if flows.len() >= MAX_FLOWS {
                        continue;
                    }
                    match open_flow(ctx, &conns, id, &target, relay.clone(), from).await {
                        Ok(f) => {
                            flows.insert(key.clone(), f);
                        }
                        Err(e) => {
                            tracing::debug!("#{id} UDP {target} 无法建立：{e}");
                            continue;
                        }
                    }
                }
                let Some(f) = flows.get_mut(&key) else { continue };
                f.last = Instant::now();
                let payload = &buf[off..n];
                if f.sock.send_to(payload, f.remote).await.is_ok() {
                    let len = payload.len() as u64;
                    f.guard.info.up.fetch_add(len, Ordering::Relaxed);
                    f.counters.up.fetch_add(len, Ordering::Relaxed);
                }
            }
        }
    }
    tracing::debug!("#{id} UDP 关联结束（{} 个流）", flows.len());
}
