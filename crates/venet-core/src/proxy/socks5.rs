//! SOCKS5 (RFC 1928) server side: no authentication, CONNECT only.
//! UDP ASSOCIATE and BIND are answered with "command not supported" (M1).

use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

use super::Target;

pub const REP_SUCCEEDED: u8 = 0x00;
pub const REP_GENERAL_FAILURE: u8 = 0x01;
pub const REP_NETWORK_UNREACHABLE: u8 = 0x03;
pub const REP_HOST_UNREACHABLE: u8 = 0x04;
pub const REP_CONNECTION_REFUSED: u8 = 0x05;
pub const REP_TTL_EXPIRED: u8 = 0x06;
pub const REP_COMMAND_NOT_SUPPORTED: u8 = 0x07;
pub const REP_ADDRESS_NOT_SUPPORTED: u8 = 0x08;

#[derive(Debug, thiserror::Error)]
pub enum HandshakeError {
    #[error("不是 SOCKS5 请求（版本 {0}）")]
    Version(u8),
    #[error("客户端不支持无认证方式")]
    NoAcceptableMethod,
    #[error("不支持的命令 {0}（目前只支持 CONNECT）")]
    Command(u8),
    #[error("不支持的地址类型 {0}")]
    AddressType(u8),
    #[error("域名无效")]
    BadDomain,
    #[error("{0}")]
    Io(#[from] std::io::Error),
}

/// Method negotiation + request. Returns the CONNECT target.
/// On protocol errors the appropriate reply has already been sent.
pub async fn handshake(s: &mut TcpStream) -> Result<Target, HandshakeError> {
    let mut head = [0u8; 2];
    s.read_exact(&mut head).await?;
    if head[0] != 5 {
        return Err(HandshakeError::Version(head[0]));
    }
    let mut methods = vec![0u8; head[1] as usize];
    s.read_exact(&mut methods).await?;
    if !methods.contains(&0x00) {
        s.write_all(&[5, 0xFF]).await?;
        return Err(HandshakeError::NoAcceptableMethod);
    }
    s.write_all(&[5, 0x00]).await?;

    let mut req = [0u8; 4];
    s.read_exact(&mut req).await?;
    if req[0] != 5 {
        return Err(HandshakeError::Version(req[0]));
    }
    let target = match req[3] {
        0x01 => {
            let mut b = [0u8; 6];
            s.read_exact(&mut b).await?;
            Target::Ip(SocketAddr::new(
                Ipv4Addr::new(b[0], b[1], b[2], b[3]).into(),
                u16::from_be_bytes([b[4], b[5]]),
            ))
        }
        0x04 => {
            let mut b = [0u8; 18];
            s.read_exact(&mut b).await?;
            let mut ip = [0u8; 16];
            ip.copy_from_slice(&b[..16]);
            Target::Ip(SocketAddr::new(
                Ipv6Addr::from(ip).into(),
                u16::from_be_bytes([b[16], b[17]]),
            ))
        }
        0x03 => {
            let mut len = [0u8; 1];
            s.read_exact(&mut len).await?;
            let mut name = vec![0u8; len[0] as usize + 2];
            s.read_exact(&mut name).await?;
            let port = u16::from_be_bytes([name[name.len() - 2], name[name.len() - 1]]);
            name.truncate(name.len() - 2);
            let host = String::from_utf8(name).map_err(|_| HandshakeError::BadDomain)?;
            // Some clients send IP literals as "domains".
            match host.parse::<std::net::IpAddr>() {
                Ok(ip) => Target::Ip(SocketAddr::new(ip, port)),
                Err(_) => Target::Domain(host, port),
            }
        }
        other => {
            reply(s, REP_ADDRESS_NOT_SUPPORTED, None).await?;
            return Err(HandshakeError::AddressType(other));
        }
    };
    if req[1] != 0x01 {
        reply(s, REP_COMMAND_NOT_SUPPORTED, None).await?;
        return Err(HandshakeError::Command(req[1]));
    }
    Ok(target)
}

/// Sends a reply with the bound address (0.0.0.0:0 when unknown).
pub async fn reply(s: &mut TcpStream, rep: u8, bound: Option<SocketAddr>) -> std::io::Result<()> {
    let mut out = vec![5, rep, 0];
    match bound.unwrap_or_else(|| SocketAddr::new(Ipv4Addr::UNSPECIFIED.into(), 0)) {
        SocketAddr::V4(a) => {
            out.push(0x01);
            out.extend_from_slice(&a.ip().octets());
            out.extend_from_slice(&a.port().to_be_bytes());
        }
        SocketAddr::V6(a) => {
            out.push(0x04);
            out.extend_from_slice(&a.ip().octets());
            out.extend_from_slice(&a.port().to_be_bytes());
        }
    }
    s.write_all(&out).await
}

/// Maps a connect error to a SOCKS5 reply code.
pub fn rep_for(e: &std::io::Error) -> u8 {
    use std::io::ErrorKind::*;
    match e.kind() {
        ConnectionRefused => REP_CONNECTION_REFUSED,
        TimedOut => REP_TTL_EXPIRED,
        HostUnreachable => REP_HOST_UNREACHABLE,
        NetworkUnreachable => REP_NETWORK_UNREACHABLE,
        _ => REP_GENERAL_FAILURE,
    }
}
