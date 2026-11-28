//! HTTP proxy side of the mixed port (system-proxy mode).
//!
//! - `CONNECT host:port` → tunnel (HTTPS and anything else).
//! - Absolute-form requests (`GET http://host/path`) → forwarded once in
//!   origin form with `Connection: close`; the client opens a new connection
//!   for its next request.

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

use super::Target;

const MAX_HEAD: usize = 64 * 1024;

#[derive(Debug)]
pub enum HttpRequest {
    Connect(Target),
    /// Forward: target, rewritten head (origin form), bytes after the head.
    Forward(Target, Vec<u8>, Vec<u8>),
}

#[derive(Debug, thiserror::Error)]
pub enum HttpError {
    #[error("请求头过大或不完整")]
    BadHead,
    #[error("不支持的请求：{0}")]
    Unsupported(String),
    #[error("{0}")]
    Io(#[from] std::io::Error),
}

fn parse_authority(auth: &str, default_port: u16) -> Option<Target> {
    let auth = auth.trim();
    if auth.is_empty() {
        return None;
    }
    // [v6]:port
    if let Some(rest) = auth.strip_prefix('[') {
        let (host, tail) = rest.split_once(']')?;
        let port = match tail.strip_prefix(':') {
            Some(p) => p.parse().ok()?,
            None => default_port,
        };
        let ip: std::net::IpAddr = host.parse().ok()?;
        return Some(Target::Ip(std::net::SocketAddr::new(ip, port)));
    }
    let (host, port) = match auth.rsplit_once(':') {
        Some((h, p)) if !h.contains(':') => (h, p.parse().ok()?),
        _ => (auth, default_port),
    };
    Some(match host.parse::<std::net::IpAddr>() {
        Ok(ip) => Target::Ip(std::net::SocketAddr::new(ip, port)),
        Err(_) => Target::Domain(host.to_string(), port),
    })
}

/// Reads and parses the request head.
pub async fn read_request(s: &mut TcpStream) -> Result<HttpRequest, HttpError> {
    let mut buf = Vec::with_capacity(4096);
    let head_end = loop {
        let mut chunk = [0u8; 4096];
        let n = s.read(&mut chunk).await?;
        if n == 0 {
            return Err(HttpError::BadHead);
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(p) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break p + 4;
        }
        if buf.len() > MAX_HEAD {
            return Err(HttpError::BadHead);
        }
    };
    let head = std::str::from_utf8(&buf[..head_end]).map_err(|_| HttpError::BadHead)?;
    let rest = buf[head_end..].to_vec();
    let mut lines = head.split("\r\n");
    let request_line = lines.next().ok_or(HttpError::BadHead)?;
    let mut parts = request_line.split_whitespace();
    let (method, uri, version) = (
        parts.next().ok_or(HttpError::BadHead)?,
        parts.next().ok_or(HttpError::BadHead)?,
        parts.next().unwrap_or("HTTP/1.1"),
    );

    if method.eq_ignore_ascii_case("CONNECT") {
        let t = parse_authority(uri, 443).ok_or_else(|| HttpError::Unsupported(uri.to_string()))?;
        return Ok(HttpRequest::Connect(t));
    }

    let Some(after_scheme) = uri
        .strip_prefix("http://")
        .or_else(|| uri.strip_prefix("HTTP://"))
    else {
        return Err(HttpError::Unsupported(format!("{method} {uri}")));
    };
    let (authority, path) = match after_scheme.find('/') {
        Some(i) => (&after_scheme[..i], &after_scheme[i..]),
        None => (after_scheme, "/"),
    };
    let target =
        parse_authority(authority, 80).ok_or_else(|| HttpError::Unsupported(uri.to_string()))?;

    let mut out = format!("{method} {path} {version}\r\n");
    let mut has_host = false;
    for line in lines.filter(|l| !l.is_empty()) {
        let name = line
            .split(':')
            .next()
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        match name.as_str() {
            "proxy-connection" | "proxy-authorization" | "connection" | "keep-alive" => continue,
            "host" => has_host = true,
            _ => {}
        }
        out.push_str(line);
        out.push_str("\r\n");
    }
    if !has_host {
        out.push_str(&format!("Host: {authority}\r\n"));
    }
    out.push_str("Connection: close\r\n\r\n");
    Ok(HttpRequest::Forward(target, out.into_bytes(), rest))
}

pub async fn reply_error(s: &mut TcpStream, code: u16, reason: &str, msg: &str) {
    let body = format!("VeNet: {msg}\n");
    let resp = format!(
        "HTTP/1.1 {code} {reason}\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = s.write_all(resp.as_bytes()).await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn authorities() {
        assert!(
            matches!(parse_authority("example.com:8443", 443), Some(Target::Domain(h, 8443)) if h == "example.com")
        );
        assert!(
            matches!(parse_authority("example.com", 80), Some(Target::Domain(h, 80)) if h == "example.com")
        );
        assert!(
            matches!(parse_authority("1.2.3.4:443", 80), Some(Target::Ip(a)) if a.port() == 443)
        );
        assert!(
            matches!(parse_authority("[2001:db8::1]:8080", 80), Some(Target::Ip(a)) if a.port() == 8080)
        );
        assert!(parse_authority("", 80).is_none());
    }
}
