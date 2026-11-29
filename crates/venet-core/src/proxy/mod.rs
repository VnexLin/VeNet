//! Mixed entry (SOCKS5 TCP/UDP + HTTP proxy) → scheduler → bound outbound → relay.

pub mod http;
pub mod relay;
pub mod socks5;
pub mod udp;

use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::Serialize;
use tokio::io::AsyncWriteExt;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Semaphore;
use tokio::task::JoinHandle;

use crate::conntrack::{ConnInfo, ConnTable, now_ms};
use crate::dialer;
use crate::dns::{DnsError, Resolver};
use crate::outbound::{DIRECT_ID, Outbound, OutboundSet};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
/// Try at most this many addresses per exit for one domain.
const ADDRS_PER_EXIT: usize = 2;
const MAX_CONNECTIONS: usize = 4096;

#[derive(Debug, Clone)]
pub enum Target {
    Ip(SocketAddr),
    Domain(String, u16),
}

impl std::fmt::Display for Target {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Target::Ip(a) => write!(f, "{a}"),
            Target::Domain(h, p) => write!(f, "{h}:{p}"),
        }
    }
}

/// Addresses that must not be bonded: they are only reachable via the
/// system's own routes (loopback, private LANs, link-local).
/// IPv4 destinations the routing table sends somewhere other than the default
/// exit, through a more specific route (Tailscale 100.64/10, a VPN's subnets,
/// a campus VPN...). Those are only reachable through that adapter, so they
/// must not be bonded onto a physical one.
pub(crate) fn routed_elsewhere(ip: IpAddr) -> bool {
    use crate::netif::discover::best_interface_v4;
    let IpAddr::V4(v4) = ip else { return false };
    let reference = std::net::Ipv4Addr::new(223, 5, 5, 5);
    match (best_interface_v4(v4), best_interface_v4(reference)) {
        (Some(a), Some(b)) => a != b,
        _ => false,
    }
}

/// Destinations that bypass bonding and use the system's own routes.
pub(crate) fn bypass(ip: IpAddr) -> bool {
    is_local(ip) || routed_elsewhere(ip)
}

pub(crate) fn is_local(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            v4.is_loopback() || v4.is_private() || v4.is_link_local() || v4.is_unspecified()
        }
        IpAddr::V6(v6) => {
            let s0 = v6.segments()[0];
            v6.is_loopback()
                || v6.is_unspecified()
                || (s0 & 0xfe00) == 0xfc00
                || (s0 & 0xffc0) == 0xfe80
        }
    }
}

pub struct ProxyCtx {
    pub outbounds: Arc<OutboundSet>,
    pub resolver: Resolver,
    pub conns: Arc<ConnTable>,
}

struct Connected {
    stream: TcpStream,
    /// `None` = system default route.
    outbound: Option<Arc<Outbound>>,
    remote: SocketAddr,
}

#[derive(Debug)]
struct ConnectError {
    rep: u8,
    msg: String,
}

async fn connect_direct(target: &Target) -> Result<Connected, ConnectError> {
    let addrs: Vec<SocketAddr> = match target {
        Target::Ip(a) => vec![*a],
        Target::Domain(h, p) => tokio::net::lookup_host((h.as_str(), *p))
            .await
            .map_err(|e| ConnectError {
                rep: socks5::REP_HOST_UNREACHABLE,
                msg: format!("系统 DNS 解析失败：{e}"),
            })?
            .collect(),
    };
    let mut last = ConnectError {
        rep: socks5::REP_HOST_UNREACHABLE,
        msg: "没有可用地址".into(),
    };
    for addr in addrs.into_iter().take(ADDRS_PER_EXIT) {
        match tokio::time::timeout(CONNECT_TIMEOUT, TcpStream::connect(addr)).await {
            Ok(Ok(stream)) => {
                return Ok(Connected {
                    stream,
                    outbound: None,
                    remote: addr,
                });
            }
            Ok(Err(e)) => {
                last = ConnectError {
                    rep: socks5::rep_for(&e),
                    msg: format!("{addr}：{e}"),
                }
            }
            Err(_) => {
                last = ConnectError {
                    rep: socks5::REP_TTL_EXPIRED,
                    msg: format!("{addr}：连接超时"),
                }
            }
        }
    }
    Err(last)
}

/// Errors that may mean the exit itself is cut off (a refused connection
/// proves the path works, so it does not count).
fn path_failure(e: &std::io::Error) -> bool {
    use std::io::ErrorKind::*;
    matches!(e.kind(), TimedOut | NetworkUnreachable | HostUnreachable | AddrNotAvailable)
}

/// Picks exits round-robin (working exits first) and fails over to the next
/// exit on error.
async fn connect(ctx: &ProxyCtx, id: u64, target: &Target) -> Result<Connected, ConnectError> {
    if let Target::Ip(a) = target
        && bypass(a.ip())
    {
        return connect_direct(target).await;
    }
    let order = ctx.outbounds.pick_order();
    if order.is_empty() {
        tracing::debug!("#{id} 没有可用出口，走系统默认路由");
        return connect_direct(target).await;
    }

    let mut last = ConnectError {
        rep: socks5::REP_NETWORK_UNREACHABLE,
        msg: "没有可用出口".into(),
    };
    for ob in order {
        let addrs: Vec<SocketAddr> = match target {
            Target::Ip(a) if a.is_ipv6() && ob.v6.is_none() => {
                last = ConnectError {
                    rep: socks5::REP_NETWORK_UNREACHABLE,
                    msg: format!("{} 没有 IPv6 地址", ob.name),
                };
                continue;
            }
            Target::Ip(a) => vec![*a],
            Target::Domain(h, p) => match ctx.resolver.resolve_v4(&ob, h).await {
                Ok(v) => v
                    .into_iter()
                    .take(ADDRS_PER_EXIT)
                    .map(|ip| SocketAddr::new(ip.into(), *p))
                    .collect(),
                Err(DnsError::NxDomain(h)) | Err(DnsError::BadName(h)) => {
                    return Err(ConnectError {
                        rep: socks5::REP_HOST_UNREACHABLE,
                        msg: format!("域名不存在或无效：{h}"),
                    });
                }
                Err(e) => {
                    ctx.outbounds.suspect(&ob);
                    tracing::debug!("#{id} 经 {} 解析 {target} 失败：{e}", ob.name);
                    last = ConnectError {
                        rep: socks5::REP_HOST_UNREACHABLE,
                        msg: format!("经 {} 解析失败：{e}", ob.name),
                    };
                    continue;
                }
            },
        };
        for addr in addrs {
            let (local, if_index) = match addr {
                SocketAddr::V4(_) => (IpAddr::V4(ob.v4), ob.if_index),
                SocketAddr::V6(_) => match ob.v6 {
                    Some(v6) => (IpAddr::V6(v6), ob.ipv6_if_index),
                    None => continue,
                },
            };
            match dialer::connect_tcp(local, if_index, addr, CONNECT_TIMEOUT).await {
                Ok(stream) => {
                    ctx.outbounds.confirm(&ob);
                    return Ok(Connected {
                        stream,
                        outbound: Some(ob),
                        remote: addr,
                    });
                }
                Err(e) => {
                    if path_failure(&e) {
                        ctx.outbounds.suspect(&ob);
                    }
                    tracing::debug!("#{id} 经 {} 连接 {addr} 失败：{e}，尝试下一个", ob.name);
                    last = ConnectError {
                        rep: socks5::rep_for(&e),
                        msg: format!("经 {} 连接 {addr} 失败：{e}", ob.name),
                    };
                }
            }
        }
    }
    Err(last)
}

const CONNECT_OK: &[u8] = b"HTTP/1.1 200 Connection Established

";

/// How to answer the client once the outbound connection is up (or failed).
enum Reply {
    Socks,
    HttpConnect,
    /// Plain HTTP: send the rewritten request (and any body bytes) upstream.
    HttpForward(Vec<u8>),
}

/// One client connection on the mixed port: SOCKS5 if the first byte is 0x05,
/// otherwise HTTP proxy.
async fn handle(ctx: Arc<ProxyCtx>, mut client: TcpStream, peer: SocketAddr) {
    let id = ctx.conns.next_id();
    let mut first = [0u8; 1];
    match tokio::time::timeout(HANDSHAKE_TIMEOUT, client.peek(&mut first)).await {
        Ok(Ok(1)) => {}
        _ => return,
    }

    if first[0] == 0x05 {
        let (cmd, target) =
            match tokio::time::timeout(HANDSHAKE_TIMEOUT, socks5::handshake(&mut client)).await {
                Ok(Ok(t)) => t,
                Ok(Err(e)) => {
                    tracing::debug!("#{id} 来自 {peer} 的 SOCKS5 握手失败：{e}");
                    return;
                }
                Err(_) => {
                    tracing::debug!("#{id} 来自 {peer} 的 SOCKS5 握手超时");
                    return;
                }
            };
        if cmd == socks5::Command::UdpAssociate {
            udp::associate(&ctx, client, peer, id).await;
            return;
        }
        tunnel(&ctx, client, peer, id, target, Reply::Socks).await;
        return;
    }

    let req = match tokio::time::timeout(HANDSHAKE_TIMEOUT, http::read_request(&mut client)).await {
        Ok(Ok(r)) => r,
        Ok(Err(e)) => {
            tracing::debug!("#{id} 来自 {peer} 的 HTTP 代理请求无效：{e}");
            http::reply_error(&mut client, 400, "Bad Request", &e.to_string()).await;
            return;
        }
        Err(_) => return,
    };
    match req {
        http::HttpRequest::Connect(t) => {
            tunnel(&ctx, client, peer, id, t, Reply::HttpConnect).await
        }
        http::HttpRequest::Forward(t, mut head, rest) => {
            head.extend_from_slice(&rest);
            tunnel(&ctx, client, peer, id, t, Reply::HttpForward(head)).await
        }
    }
}

async fn tunnel(
    ctx: &ProxyCtx,
    mut client: TcpStream,
    peer: SocketAddr,
    id: u64,
    target: Target,
    reply: Reply,
) {
    let started = Instant::now();
    let connected = match connect(ctx, id, &target).await {
        Ok(c) => c,
        Err(e) => {
            tracing::warn!("#{id} {target} 连接失败：{}", e.msg);
            match reply {
                Reply::Socks => {
                    let _ = socks5::reply(&mut client, e.rep, None).await;
                }
                _ => http::reply_error(&mut client, 502, "Bad Gateway", &e.msg).await,
            }
            return;
        }
    };
    let bound = connected.stream.local_addr().ok();
    let mut remote = connected.stream;
    let ok = match reply {
        Reply::Socks => socks5::reply(&mut client, socks5::REP_SUCCEEDED, bound)
            .await
            .is_ok(),
        Reply::HttpConnect => client.write_all(CONNECT_OK).await.is_ok(),
        Reply::HttpForward(bytes) => remote.write_all(&bytes).await.is_ok(),
    };
    if !ok {
        return;
    }
    let _ = client.set_nodelay(true);
    let _ = remote.set_nodelay(true);

    let (ob_id, ob_name, counters) = match &connected.outbound {
        Some(ob) => (ob.id.clone(), ob.name.clone(), ob.counters.clone()),
        None => (
            DIRECT_ID.to_string(),
            "系统默认路由".to_string(),
            ctx.outbounds.counters_for(DIRECT_ID),
        ),
    };
    tracing::info!(
        "#{id} {target} → 出口 {ob_name}（{} → {}，{} ms）",
        bound.map(|b| b.ip().to_string()).unwrap_or_default(),
        connected.remote,
        started.elapsed().as_millis()
    );

    let guard = ctx.conns.insert(ConnInfo {
        id,
        client: peer,
        target: target.to_string(),
        remote: connected.remote,
        outbound_id: ob_id,
        outbound_name: ob_name.clone(),
        started_ms: now_ms(),
        up: Default::default(),
        down: Default::default(),
    });
    counters
        .active
        .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let info = guard.info.clone();
    let result = relay::relay(
        client,
        remote,
        [&info.up, &counters.up],
        [&info.down, &counters.down],
    )
    .await;
    counters
        .active
        .fetch_sub(1, std::sync::atomic::Ordering::Relaxed);
    let (up, down) = (
        info.up.load(std::sync::atomic::Ordering::Relaxed),
        info.down.load(std::sync::atomic::Ordering::Relaxed),
    );
    match result {
        Ok(()) => tracing::debug!(
            "#{id} 关闭（{ob_name}，上行 {up} B，下行 {down} B，{} s）",
            started.elapsed().as_secs()
        ),
        Err(e) => tracing::debug!("#{id} 中断：{e}（{ob_name}，上行 {up} B，下行 {down} B）"),
    }
}

async fn accept_loop(ctx: Arc<ProxyCtx>, listener: TcpListener) {
    let limit = Arc::new(Semaphore::new(MAX_CONNECTIONS));
    loop {
        let permit = match limit.clone().acquire_owned().await {
            Ok(p) => p,
            Err(_) => return,
        };
        match listener.accept().await {
            Ok((sock, peer)) => {
                let ctx = ctx.clone();
                tokio::spawn(async move {
                    handle(ctx, sock, peer).await;
                    drop(permit);
                });
            }
            Err(e) => {
                tracing::warn!("接受代理连接失败：{e}");
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        }
    }
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct EntryStatus {
    /// Listening address while running.
    pub listen: Option<String>,
    pub running: bool,
    pub error: Option<String>,
}

/// Owns the SOCKS5 listener task.
pub struct ProxyController {
    ctx: Arc<ProxyCtx>,
    state: tokio::sync::Mutex<(Option<JoinHandle<()>>, EntryStatus)>,
}

impl ProxyController {
    pub fn new(ctx: Arc<ProxyCtx>) -> Self {
        Self {
            ctx,
            state: tokio::sync::Mutex::new((None, EntryStatus::default())),
        }
    }

    pub async fn status(&self) -> EntryStatus {
        self.state.lock().await.1.clone()
    }

    /// Starts listening on `addr` (restarting if it was on another address),
    /// or stops when `addr` is `None`. Existing connections keep running.
    pub async fn set(&self, addr: Option<SocketAddr>) -> EntryStatus {
        let mut st = self.state.lock().await;
        let want = addr.map(|a| a.to_string());
        if st.1.running && st.1.listen == want {
            return st.1.clone();
        }
        if let Some(task) = st.0.take() {
            task.abort();
            tracing::info!("SOCKS5 入口已关闭");
        }
        st.1 = EntryStatus::default();
        let Some(addr) = addr else {
            return st.1.clone();
        };
        match TcpListener::bind(addr).await {
            Ok(listener) => {
                tracing::info!("SOCKS5 入口已启动：{addr}");
                st.0 = Some(tokio::spawn(accept_loop(self.ctx.clone(), listener)));
                st.1 = EntryStatus {
                    listen: want,
                    running: true,
                    error: None,
                };
            }
            Err(e) => {
                let msg = format!("无法监听 {addr}：{e}（端口可能被占用）");
                tracing::warn!("{msg}");
                st.1.error = Some(msg);
            }
        }
        st.1.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_addresses_bypass_bonding() {
        for ip in [
            "127.0.0.1",
            "10.6.0.1",
            "192.168.1.1",
            "172.16.5.4",
            "169.254.1.1",
            "::1",
            "fe80::1",
            "fd00::1",
        ] {
            assert!(is_local(ip.parse().unwrap()), "{ip}");
        }
        for ip in ["223.5.5.5", "1.1.1.1", "2001:4860::8888", "198.18.0.1"] {
            assert!(!is_local(ip.parse().unwrap()), "{ip}");
        }
    }
}
