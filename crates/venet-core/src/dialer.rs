//! Outbound connections forced through a specific adapter (PROJECT_PLAN §5.5).
//!
//! Each socket is bound to a local address of the adapter **and** pinned with
//! `IP_UNICAST_IF` / `IPV6_UNICAST_IF`, so the routing table (and any TUN
//! adapter such as Mihomo's) is bypassed. No special permissions needed.

use std::net::{IpAddr, SocketAddr};
use std::os::windows::io::AsRawSocket;
use std::time::{Duration, Instant};

use serde::Serialize;
use tokio::net::{TcpSocket, TcpStream};
use windows::Win32::Networking::WinSock::{IPPROTO_IP, IPPROTO_IPV6, SOCKET, setsockopt};

/// `IP_UNICAST_IF` / `IPV6_UNICAST_IF` (ws2ipdef.h).
const IP_UNICAST_IF: i32 = 31;
const IPV6_UNICAST_IF: i32 = 31;

/// Pins `socket` to the interface `if_index`.
/// IPv4 expects the index in network byte order, IPv6 in host byte order.
pub fn pin_to_interface(
    socket: &impl AsRawSocket,
    family_v6: bool,
    if_index: u32,
) -> std::io::Result<()> {
    let s = SOCKET(socket.as_raw_socket() as usize);
    let (level, opt, value) = if family_v6 {
        (IPPROTO_IPV6.0, IPV6_UNICAST_IF, if_index)
    } else {
        (IPPROTO_IP.0, IP_UNICAST_IF, if_index.to_be())
    };
    let ret = unsafe { setsockopt(s, level, opt, Some(&value.to_ne_bytes())) };
    if ret != 0 {
        Err(std::io::Error::last_os_error())
    } else {
        Ok(())
    }
}

/// Opens a TCP connection to `target` from `local` through interface `if_index`.
pub async fn connect_tcp(
    local: IpAddr,
    if_index: u32,
    target: SocketAddr,
    timeout: Duration,
) -> std::io::Result<TcpStream> {
    if local.is_ipv4() != target.is_ipv4() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "本地地址与目标地址的协议族不一致",
        ));
    }
    let socket = if target.is_ipv4() {
        TcpSocket::new_v4()?
    } else {
        TcpSocket::new_v6()?
    };
    pin_to_interface(&socket, target.is_ipv6(), if_index)?;
    socket.bind(SocketAddr::new(local, 0))?;
    match tokio::time::timeout(timeout, socket.connect(target)).await {
        Ok(r) => r,
        Err(_) => Err(std::io::Error::new(
            std::io::ErrorKind::TimedOut,
            "连接超时",
        )),
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ProbeResult {
    pub ok: bool,
    pub latency_ms: Option<u32>,
    pub local: String,
    pub target: Option<String>,
    pub error: Option<String>,
}

/// Public TCP endpoints used to check that an adapter reaches the Internet
/// (AliDNS and DNSPod, reachable from mainland campus networks).
pub const PROBE_TARGETS: &[&str] = &["223.5.5.5:53", "119.29.29.29:53"];

/// TCP handshake through the adapter; succeeds on the first reachable target.
/// Does not rely on Windows NCSI, which may report a working tether as offline.
pub async fn probe(local: IpAddr, if_index: u32) -> ProbeResult {
    let mut last_err = None;
    for t in PROBE_TARGETS {
        let target: SocketAddr = t.parse().expect("valid probe target");
        let started = Instant::now();
        match connect_tcp(local, if_index, target, Duration::from_secs(3)).await {
            Ok(_stream) => {
                return ProbeResult {
                    ok: true,
                    latency_ms: Some(started.elapsed().as_millis().min(u32::MAX as u128) as u32),
                    local: local.to_string(),
                    target: Some(t.to_string()),
                    error: None,
                };
            }
            Err(e) => last_err = Some(format!("{t}：{e}")),
        }
    }
    ProbeResult {
        ok: false,
        latency_ms: None,
        local: local.to_string(),
        target: None,
        error: last_err,
    }
}
