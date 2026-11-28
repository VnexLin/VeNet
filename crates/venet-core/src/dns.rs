//! Minimal DNS (A record) client that sends its queries through a specific
//! exit (PROJECT_PLAN §5.6: "resolve on the line you connect on").
//!
//! Why not the system resolver: with Clash/mihomo TUN in fake-ip mode the
//! system resolver returns 198.18.x.x addresses that only mean something
//! inside the TUN; a socket pinned to a physical adapter cannot reach them.
//! Also, CDNs pick nodes by resolver location, so resolving via the same line
//! avoids landing on a node that is slow from that line.
//!
//! Queries are pinned with `IP_UNICAST_IF`, so a TUN's DNS hijack is bypassed too.

use std::collections::HashMap;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use tokio::net::UdpSocket;

use crate::dialer::pin_to_interface;
use crate::outbound::Outbound;

/// Public resolvers tried after the adapter's own DNS servers.
const FALLBACK_SERVERS: [Ipv4Addr; 2] =
    [Ipv4Addr::new(223, 5, 5, 5), Ipv4Addr::new(119, 29, 29, 29)];
const QUERY_TIMEOUT: Duration = Duration::from_secs(2);
const MIN_TTL: u32 = 10;
const MAX_TTL: u32 = 300;

#[derive(Debug, thiserror::Error)]
pub enum DnsError {
    #[error("域名格式不正确：{0}")]
    BadName(String),
    #[error("域名不存在：{0}")]
    NxDomain(String),
    #[error("{0} 没有 IPv4 地址")]
    NoAddress(String),
    #[error("DNS 解析失败：{0}")]
    Failed(String),
}

/// Encodes an A/IN query. Returns `None` for names that are not valid DNS names.
pub fn build_query(id: u16, host: &str) -> Option<Vec<u8>> {
    let host = host.trim_end_matches('.');
    if host.is_empty() || host.len() > 253 {
        return None;
    }
    let mut q = Vec::with_capacity(18 + host.len());
    q.extend_from_slice(&id.to_be_bytes());
    q.extend_from_slice(&[0x01, 0x00]); // RD
    q.extend_from_slice(&[0, 1, 0, 0, 0, 0, 0, 0]); // QD=1, AN=NS=AR=0
    for label in host.split('.') {
        let bytes = label.as_bytes();
        if bytes.is_empty()
            || bytes.len() > 63
            || !bytes
                .iter()
                .all(|b| b.is_ascii_alphanumeric() || *b == b'-' || *b == b'_')
        {
            return None;
        }
        q.push(bytes.len() as u8);
        q.extend(bytes.iter().map(|b| b.to_ascii_lowercase()));
    }
    q.push(0);
    q.extend_from_slice(&[0, 1, 0, 1]); // QTYPE=A, QCLASS=IN
    Some(q)
}

/// Skips an encoded (possibly compressed) name starting at `pos`.
fn skip_name(msg: &[u8], mut pos: usize) -> Option<usize> {
    loop {
        let len = *msg.get(pos)?;
        if len & 0xC0 == 0xC0 {
            return Some(pos + 2);
        }
        if len & 0xC0 != 0 {
            return None;
        }
        if len == 0 {
            return Some(pos + 1);
        }
        pos += 1 + len as usize;
    }
}

fn be16(msg: &[u8], pos: usize) -> Option<u16> {
    Some(u16::from_be_bytes([*msg.get(pos)?, *msg.get(pos + 1)?]))
}

fn be32(msg: &[u8], pos: usize) -> Option<u32> {
    Some(u32::from_be_bytes([
        *msg.get(pos)?,
        *msg.get(pos + 1)?,
        *msg.get(pos + 2)?,
        *msg.get(pos + 3)?,
    ]))
}

#[derive(Debug, PartialEq, Eq)]
pub enum Answer {
    Addrs(Vec<Ipv4Addr>, u32),
    NxDomain,
    /// Truncated or server failure: try the next server.
    Retry(String),
}

/// Parses a response to the query with `id`. `None` = malformed / not ours.
pub fn parse_response(id: u16, msg: &[u8]) -> Option<Answer> {
    if be16(msg, 0)? != id {
        return None;
    }
    let flags = be16(msg, 2)?;
    if flags & 0x8000 == 0 {
        return None; // not a response
    }
    if flags & 0x0200 != 0 {
        return Some(Answer::Retry("响应被截断".into()));
    }
    match flags & 0x000F {
        0 => {}
        3 => return Some(Answer::NxDomain),
        rcode => return Some(Answer::Retry(format!("服务器返回错误码 {rcode}"))),
    }
    let qd = be16(msg, 4)?;
    let an = be16(msg, 6)?;
    let mut pos = 12;
    for _ in 0..qd {
        pos = skip_name(msg, pos)? + 4;
    }
    let mut addrs = Vec::new();
    let mut ttl = u32::MAX;
    for _ in 0..an {
        pos = skip_name(msg, pos)?;
        let rtype = be16(msg, pos)?;
        let class = be16(msg, pos + 2)?;
        let rttl = be32(msg, pos + 4)?;
        let rdlen = be16(msg, pos + 8)? as usize;
        let data = msg.get(pos + 10..pos + 10 + rdlen)?;
        if rtype == 1 && class == 1 && rdlen == 4 {
            addrs.push(Ipv4Addr::new(data[0], data[1], data[2], data[3]));
            ttl = ttl.min(rttl);
        }
        pos += 10 + rdlen;
    }
    Some(Answer::Addrs(addrs, ttl))
}

type CacheKey = (String, String);

/// Per-exit A-record cache.
pub struct Resolver {
    cache: Mutex<HashMap<CacheKey, (Vec<Ipv4Addr>, Instant)>>,
}

impl Resolver {
    pub fn new() -> Self {
        Self {
            cache: Mutex::new(HashMap::new()),
        }
    }

    fn cached(&self, key: &CacheKey) -> Option<Vec<Ipv4Addr>> {
        let mut cache = self.cache.lock().unwrap_or_else(|p| p.into_inner());
        match cache.get(key) {
            Some((addrs, until)) if *until > Instant::now() => Some(addrs.clone()),
            Some(_) => {
                cache.remove(key);
                None
            }
            None => None,
        }
    }

    /// IPv4 addresses of `host`, queried through exit `ob`.
    pub async fn resolve_v4(&self, ob: &Outbound, host: &str) -> Result<Vec<Ipv4Addr>, DnsError> {
        let host = host.trim_end_matches('.').to_ascii_lowercase();
        validate_host(&host)?;
        let key = (ob.id.clone(), host.clone());
        if let Some(addrs) = self.cached(&key) {
            return Ok(addrs);
        }

        let mut servers: Vec<Ipv4Addr> = ob.dns_v4.clone();
        for s in FALLBACK_SERVERS {
            if !servers.contains(&s) {
                servers.push(s);
            }
        }

        let mut last_err = String::from("没有可用的 DNS 服务器");
        for server in servers {
            match query(ob, server, &host).await {
                Ok(Answer::Addrs(addrs, ttl)) if !addrs.is_empty() => {
                    let ttl = ttl.clamp(MIN_TTL, MAX_TTL);
                    self.cache.lock().unwrap_or_else(|p| p.into_inner()).insert(
                        key,
                        (
                            addrs.clone(),
                            Instant::now() + Duration::from_secs(ttl as u64),
                        ),
                    );
                    return Ok(addrs);
                }
                Ok(Answer::Addrs(..)) => return Err(DnsError::NoAddress(host)),
                Ok(Answer::NxDomain) => return Err(DnsError::NxDomain(host)),
                Ok(Answer::Retry(e)) => last_err = format!("{server}：{e}"),
                Err(e) => last_err = format!("{server}：{e}"),
            }
        }
        Err(DnsError::Failed(last_err))
    }
}

async fn query(ob: &Outbound, server: Ipv4Addr, host: &str) -> Result<Answer, String> {
    let mut idb = [0u8; 2];
    getrandom::fill(&mut idb).map_err(|e| e.to_string())?;
    let id = u16::from_ne_bytes(idb);
    let packet = build_query(id, host).ok_or_else(|| format!("域名格式不正确：{host}"))?;

    let sock = UdpSocket::bind(SocketAddr::new(ob.v4.into(), 0))
        .await
        .map_err(|e| e.to_string())?;
    pin_to_interface(&sock, false, ob.if_index).map_err(|e| e.to_string())?;
    sock.send_to(&packet, SocketAddr::new(server.into(), 53))
        .await
        .map_err(|e| e.to_string())?;

    let deadline = tokio::time::Instant::now() + QUERY_TIMEOUT;
    let mut buf = [0u8; 1500];
    loop {
        let (n, from) = tokio::time::timeout_at(deadline, sock.recv_from(&mut buf))
            .await
            .map_err(|_| "超时".to_string())?
            .map_err(|e| e.to_string())?;
        if from.ip() != std::net::IpAddr::V4(server) {
            continue;
        }
        if let Some(answer) = parse_response(id, &buf[..n]) {
            return Ok(answer);
        }
    }
}

pub fn validate_host(host: &str) -> Result<(), DnsError> {
    build_query(0, host)
        .map(|_| ())
        .ok_or_else(|| DnsError::BadName(host.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_query() {
        let q = build_query(0x1234, "Example.com.").unwrap();
        assert_eq!(&q[..4], &[0x12, 0x34, 0x01, 0x00]);
        assert_eq!(&q[12..], b"\x07example\x03com\x00\x00\x01\x00\x01");
        assert!(build_query(1, "").is_none());
        assert!(build_query(1, "a..b").is_none());
        assert!(build_query(1, "bad host").is_none());
        assert!(build_query(1, &"a".repeat(64)).is_none());
    }

    /// Real response shape: example.com → CNAME → two A records, with compression.
    #[test]
    fn parses_response_with_cname_and_compression() {
        let mut m = vec![0x12, 0x34, 0x81, 0x80, 0, 1, 0, 3, 0, 0, 0, 0];
        m.extend_from_slice(b"\x03www\x07example\x03com\x00\x00\x01\x00\x01");
        // CNAME www.example.com -> cdn.example.com (pointer to "example.com" at offset 16)
        m.extend_from_slice(&[
            0xC0, 12, 0, 5, 0, 1, 0, 0, 0, 60, 0, 6, 3, b'c', b'd', b'n', 0xC0, 16,
        ]);
        let cname_target = 12 + 21 + 12;
        m.extend_from_slice(&[
            0xC0,
            cname_target as u8,
            0,
            1,
            0,
            1,
            0,
            0,
            0,
            120,
            0,
            4,
            1,
            2,
            3,
            4,
        ]);
        m.extend_from_slice(&[
            0xC0,
            cname_target as u8,
            0,
            1,
            0,
            1,
            0,
            0,
            0,
            30,
            0,
            4,
            5,
            6,
            7,
            8,
        ]);
        assert_eq!(
            parse_response(0x1234, &m),
            Some(Answer::Addrs(
                vec![Ipv4Addr::new(1, 2, 3, 4), Ipv4Addr::new(5, 6, 7, 8)],
                30
            ))
        );
        assert_eq!(parse_response(0x9999, &m), None);
    }

    #[test]
    fn parses_errors() {
        let nx = [0x00, 0x01, 0x81, 0x83, 0, 0, 0, 0, 0, 0, 0, 0];
        assert_eq!(parse_response(1, &nx), Some(Answer::NxDomain));
        let tc = [0x00, 0x01, 0x83, 0x80, 0, 0, 0, 0, 0, 0, 0, 0];
        assert!(matches!(parse_response(1, &tc), Some(Answer::Retry(_))));
        let query_not_response = [0x00, 0x01, 0x01, 0x00, 0, 0, 0, 0, 0, 0, 0, 0];
        assert_eq!(parse_response(1, &query_not_response), None);
        assert_eq!(parse_response(1, &[0, 1, 0x81]), None);
    }
}
