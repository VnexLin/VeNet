//! Minimal client for mihomo's RESTful controller, used to flip the `VeNet`
//! select group when the takeover switch changes.
//!
//! Endpoints:
//! - Clash Verge Rev exposes the controller on a named pipe
//!   (`\\.\pipe\verge-mihomo-…`, the suffix changes between installs and
//!   modes), found by prefix when no controller is configured.
//! - Any mihomo with `external-controller: 127.0.0.1:port` (loopback only).
//!
//! Permissions: the pipe created by Clash Verge is accessible to the same user
//! and to SYSTEM; no admin rights are needed for the TCP controller.

use std::net::SocketAddr;
use std::time::Duration;

use anyhow::{Context as _, anyhow, bail};
use serde::Serialize;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

use crate::config::ClashConfig;

/// Named-pipe prefixes used by Clash Verge Rev for its mihomo controller.
pub const VERGE_PIPES: &[&str] = &["verge-mihomo"];
/// Guesses for Clash Mi; set the controller explicitly if it differs.
pub const CLASH_MI_PIPES: &[&str] = &["clashmi", "clash-mi", "clash_mi"];
const TIMEOUT: Duration = Duration::from_secs(3);

#[derive(Debug, Clone)]
pub enum Endpoint {
    Tcp(SocketAddr),
    Pipe(String),
}

impl std::fmt::Display for Endpoint {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Endpoint::Tcp(a) => write!(f, "{a}"),
            Endpoint::Pipe(p) => write!(f, "{p}"),
        }
    }
}

/// Named pipes whose name starts with one of `prefixes`.
pub fn find_pipes(prefixes: &[&str]) -> Vec<String> {
    let Ok(dir) = std::fs::read_dir(r"\\.\pipe\") else {
        return Vec::new();
    };
    let mut out: Vec<String> = dir
        .filter_map(|e| e.ok())
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| {
            prefixes
                .iter()
                .any(|p| n.to_ascii_lowercase().starts_with(p))
        })
        .map(|n| format!(r"\\.\pipe\{n}"))
        .collect();
    out.sort();
    out
}

/// `controller` empty = look for a named pipe with one of `prefixes`.
pub fn resolve_endpoint(controller: &str, prefixes: &[&str]) -> anyhow::Result<Endpoint> {
    let c = controller.trim();
    if c.is_empty() || c.eq_ignore_ascii_case("auto") {
        return find_pipes(prefixes)
            .into_iter()
            .next()
            .map(Endpoint::Pipe)
            .ok_or_else(|| anyhow!("没有找到正在运行的 Clash（mihomo）控制接口"));
    }
    if c.starts_with(r"\\.\pipe\") {
        return Ok(Endpoint::Pipe(c.to_string()));
    }
    let c = c.trim_start_matches("http://").trim_end_matches('/');
    let addr: SocketAddr = c.parse().map_err(|_| {
        anyhow!("控制地址格式应为 127.0.0.1:端口 或 \\\\.\\pipe\\名称：{controller}")
    })?;
    if !addr.ip().is_loopback() {
        bail!("只支持本机的 Clash 控制地址");
    }
    Ok(Endpoint::Tcp(addr))
}

pub fn encode_segment(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

fn decode_chunked(mut body: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    loop {
        let line_end = body.windows(2).position(|w| w == b"\r\n")?;
        let size_str = std::str::from_utf8(&body[..line_end]).ok()?;
        let size = usize::from_str_radix(size_str.split(';').next()?.trim(), 16).ok()?;
        body = &body[line_end + 2..];
        if size == 0 {
            return Some(out);
        }
        out.extend_from_slice(body.get(..size)?);
        body = body.get(size + 2..)?;
    }
}

/// Parses a full `Connection: close` response into (status, body).
fn parse_response(raw: &[u8]) -> anyhow::Result<(u16, String)> {
    let head_end = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or_else(|| anyhow!("响应不完整"))?;
    let head = std::str::from_utf8(&raw[..head_end]).context("响应头不是文本")?;
    let mut lines = head.split("\r\n");
    let status: u16 = lines
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| anyhow!("无法解析响应状态"))?;
    let chunked = lines.any(|l| {
        let l = l.to_ascii_lowercase();
        l.starts_with("transfer-encoding:") && l.contains("chunked")
    });
    let body = &raw[head_end + 4..];
    let body = if chunked {
        decode_chunked(body).ok_or_else(|| anyhow!("分块响应格式错误"))?
    } else {
        body.to_vec()
    };
    Ok((status, String::from_utf8_lossy(&body).into_owned()))
}

async fn exchange<S: AsyncRead + AsyncWrite + Unpin>(
    mut s: S,
    request: &[u8],
) -> anyhow::Result<Vec<u8>> {
    s.write_all(request).await?;
    s.flush().await?;
    let mut raw = Vec::new();
    s.read_to_end(&mut raw).await?;
    Ok(raw)
}

async fn open_pipe(
    path: &str,
) -> std::io::Result<tokio::net::windows::named_pipe::NamedPipeClient> {
    const ERROR_PIPE_BUSY: i32 = 231;
    let mut tries = 0;
    loop {
        match tokio::net::windows::named_pipe::ClientOptions::new().open(path) {
            Ok(c) => return Ok(c),
            Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY) && tries < 20 => {
                tries += 1;
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            Err(e) => return Err(e),
        }
    }
}

async fn request(
    ep: &Endpoint,
    secret: &str,
    method: &str,
    path: &str,
    body: Option<&str>,
) -> anyhow::Result<(u16, String)> {
    request_with(ep, secret, method, path, body, TIMEOUT).await
}

async fn request_with(
    ep: &Endpoint,
    secret: &str,
    method: &str,
    path: &str,
    body: Option<&str>,
    timeout: Duration,
) -> anyhow::Result<(u16, String)> {
    let mut req = format!(
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\nAccept: application/json\r\n"
    );
    if !secret.is_empty() {
        req.push_str(&format!("Authorization: Bearer {secret}\r\n"));
    }
    if let Some(b) = body {
        req.push_str(&format!(
            "Content-Type: application/json\r\nContent-Length: {}\r\n",
            b.len()
        ));
    }
    req.push_str("\r\n");
    if let Some(b) = body {
        req.push_str(b);
    }
    let fut = async {
        match ep {
            Endpoint::Tcp(a) => {
                exchange(tokio::net::TcpStream::connect(a).await?, req.as_bytes()).await
            }
            Endpoint::Pipe(p) => exchange(open_pipe(p).await?, req.as_bytes()).await,
        }
    };
    let raw = tokio::time::timeout(timeout, fut)
        .await
        .map_err(|_| anyhow!("连接 Clash 控制接口超时（{ep}）"))?
        .with_context(|| format!("无法连接 Clash 控制接口（{ep}）"))?;
    let (status, body) = parse_response(&raw)?;
    if status == 401 {
        bail!("Clash 控制接口拒绝访问：密钥（secret）不正确");
    }
    Ok((status, body))
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct ClashProbe {
    pub endpoint: String,
    pub version: Option<String>,
    /// Whether the configured select group exists in the running config.
    pub group_exists: bool,
    pub group_members: Vec<String>,
    /// Currently selected member of the group.
    pub current: Option<String>,
}

pub struct Client {
    ep: Endpoint,
    secret: String,
    group: String,
}

impl Client {
    /// Controller of the bundled mihomo (named pipe + secret).
    pub fn builtin(secret: &str) -> Self {
        Self {
            ep: Endpoint::Pipe(crate::kernel::CONTROLLER_PIPE.to_string()),
            secret: secret.to_string(),
            group: String::new(),
        }
    }

    /// A controller on an explicit named pipe (tests).
    #[cfg(test)]
    pub fn pipe(path: &str, secret: &str) -> Self {
        Self {
            ep: Endpoint::Pipe(path.to_string()),
            secret: secret.to_string(),
            group: String::new(),
        }
    }

    /// Any controller request; returns (status, body).
    pub async fn raw(
        &self,
        method: &str,
        path: &str,
        body: Option<&str>,
        timeout: Duration,
    ) -> anyhow::Result<(u16, String)> {
        request_with(&self.ep, &self.secret, method, path, body, timeout).await
    }

    pub fn new(cfg: &ClashConfig, prefixes: &[&str]) -> anyhow::Result<Self> {
        Ok(Self {
            ep: resolve_endpoint(&cfg.controller, prefixes)?,
            secret: cfg.secret.clone(),
            group: cfg.group.clone(),
        })
    }

    pub async fn probe(&self) -> anyhow::Result<ClashProbe> {
        let (status, body) = request(&self.ep, &self.secret, "GET", "/version", None).await?;
        if status != 200 {
            bail!("Clash 控制接口返回 HTTP {status}");
        }
        let version = serde_json::from_str::<serde_json::Value>(&body)
            .ok()
            .and_then(|v| v.get("version").and_then(|s| s.as_str()).map(String::from));
        let mut probe = ClashProbe {
            endpoint: self.ep.to_string(),
            version,
            ..Default::default()
        };
        let path = format!("/proxies/{}", encode_segment(&self.group));
        let (status, body) = request(&self.ep, &self.secret, "GET", &path, None).await?;
        if status == 200 {
            let v: serde_json::Value = serde_json::from_str(&body).context("解析策略组信息失败")?;
            probe.group_exists = true;
            probe.current = v.get("now").and_then(|s| s.as_str()).map(String::from);
            probe.group_members = v
                .get("all")
                .and_then(|a| a.as_array())
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x.as_str().map(String::from))
                        .collect()
                })
                .unwrap_or_default();
        } else if status != 404 {
            bail!("读取策略组 {} 失败：HTTP {status}", self.group);
        }
        Ok(probe)
    }

    /// Selects `name` in the group (`PUT /proxies/{group}`).
    pub async fn select(&self, name: &str) -> anyhow::Result<()> {
        let path = format!("/proxies/{}", encode_segment(&self.group));
        let body = serde_json::json!({ "name": name }).to_string();
        let (status, resp) = request(&self.ep, &self.secret, "PUT", &path, Some(&body)).await?;
        match status {
            200 | 204 => Ok(()),
            404 => bail!(
                "Clash 配置里没有策略组 {}（请先应用 VeNet 联动脚本）",
                self.group
            ),
            _ => bail!(
                "切换策略组 {} 到 {name} 失败：HTTP {status} {resp}",
                self.group
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_plain_and_chunked() {
        let plain = b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\n{\"a\"";
        assert_eq!(parse_response(plain).unwrap(), (200, "{\"a\"".to_string()));
        let chunked = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n2\r\nde\r\n0\r\n\r\n";
        assert_eq!(parse_response(chunked).unwrap(), (200, "abcde".to_string()));
        let empty = b"HTTP/1.1 204 No Content\r\n\r\n";
        assert_eq!(parse_response(empty).unwrap(), (204, String::new()));
    }

    #[test]
    fn endpoints() {
        assert!(matches!(
            resolve_endpoint("127.0.0.1:9097", VERGE_PIPES).unwrap(),
            Endpoint::Tcp(_)
        ));
        assert!(matches!(
            resolve_endpoint(r"\\.\pipe\x", VERGE_PIPES).unwrap(),
            Endpoint::Pipe(_)
        ));
        assert!(resolve_endpoint("192.168.1.2:9097", VERGE_PIPES).is_err());
        assert_eq!(encode_segment("VeNet 并线"), "VeNet%20%E5%B9%B6%E7%BA%BF");
    }
}
