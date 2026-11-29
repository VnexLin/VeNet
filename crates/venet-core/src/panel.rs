//! Proxy panel for the bundled mihomo: proxy groups and nodes, selection,
//! latency tests, rules and connections. Everything goes through mihomo's
//! controller on the named pipe (`kernel::controller_pipe()`); the GUI never
//! talks to mihomo directly.

use std::collections::HashMap;
use std::time::Duration;

use anyhow::Context as _;
use serde::Serialize;
use serde_json::Value;
use venet_common::errcode::{self, Coded};

use crate::mihomo::{Client, encode_segment};

/// URL used for latency tests (HTTP 204, reachable through most nodes).
pub const DELAY_URL: &str = "https://www.gstatic.com/generate_204";
pub const DELAY_TIMEOUT_MS: u32 = 5000;
const SHORT: Duration = Duration::from_secs(5);

fn not_running() -> anyhow::Error {
    Coded::new(
        errcode::A_KERNEL_NOT_RUNNING,
        "内置内核没有运行。把接管模式切到「内置内核」并添加订阅后，它会自动启动（不打开接管时为待机）",
    )
    .into()
}

pub fn client(secret: &str, running: bool) -> anyhow::Result<Client> {
    if !running || secret.is_empty() {
        return Err(not_running());
    }
    Ok(Client::builtin(secret))
}

async fn call(
    c: &Client,
    method: &str,
    path: &str,
    body: Option<&str>,
    t: Duration,
) -> anyhow::Result<String> {
    let (status, body) = c.raw(method, path, body, t).await.map_err(|e| {
        Coded::new(
            errcode::A_KERNEL_API,
            format!("访问内置内核控制接口失败：{e:#}"),
        )
    })?;
    if !(200..300).contains(&status) {
        let msg = serde_json::from_str::<Value>(&body)
            .ok()
            .and_then(|v| v.get("message").and_then(Value::as_str).map(String::from))
            .unwrap_or(body);
        return Err(Coded::new(
            errcode::A_KERNEL_API,
            format!("内置内核返回 HTTP {status}：{msg}"),
        )
        .into());
    }
    Ok(body)
}

#[derive(Debug, Clone, Serialize)]
pub struct Member {
    pub name: String,
    /// `Shadowsocks`, `Vmess`, `Selector`, `URLTest`, `Direct`, ...
    #[serde(rename = "type")]
    pub kind: String,
    /// Last latency test in ms; `Some(0)` = the last test failed; `None` = never tested.
    pub delay: Option<u32>,
    pub udp: bool,
    /// For a member that is itself a group: its current choice.
    pub now: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Group {
    pub name: String,
    #[serde(rename = "type")]
    pub kind: String,
    /// Current choice (select / url-test / fallback).
    pub now: Option<String>,
    /// Only `Selector` groups accept a manual choice.
    pub selectable: bool,
    pub members: Vec<Member>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ProxiesView {
    pub mode: String,
    pub groups: Vec<Group>,
}

fn last_delay(p: &Value) -> Option<u32> {
    p.get("history")?
        .as_array()?
        .last()?
        .get("delay")?
        .as_u64()
        .map(|d| d as u32)
}

/// Group names in the order of the running config's `proxy-groups`.
pub fn group_order(config: &str) -> Vec<String> {
    crate::profile::parse_profile(config)
        .ok()
        .and_then(|m| m.get("proxy-groups").cloned())
        .and_then(|v| v.as_sequence().cloned())
        .unwrap_or_default()
        .iter()
        .filter_map(|g| g.get("name").and_then(|n| n.as_str()).map(String::from))
        .collect()
}

/// Builds the view from mihomo's `GET /proxies` map.
pub fn shape(
    proxies: &serde_json::Map<String, Value>,
    order: &[String],
    mode: &str,
) -> ProxiesView {
    let member = |name: &str| -> Member {
        let p = proxies.get(name);
        Member {
            name: name.to_string(),
            kind: p
                .and_then(|p| p.get("type"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            delay: p.and_then(last_delay),
            udp: p
                .and_then(|p| p.get("udp"))
                .and_then(Value::as_bool)
                .unwrap_or(false),
            now: p
                .and_then(|p| p.get("now"))
                .and_then(Value::as_str)
                .map(String::from),
        }
    };
    let group = |name: &str| -> Option<Group> {
        let p = proxies.get(name)?;
        let all = p.get("all")?.as_array()?;
        let kind = p
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        Some(Group {
            name: name.to_string(),
            selectable: kind == "Selector",
            kind,
            now: p.get("now").and_then(Value::as_str).map(String::from),
            members: all.iter().filter_map(Value::as_str).map(member).collect(),
        })
    };
    let mut names: Vec<String> = Vec::new();
    // GLOBAL is what counts in global mode; show it first then.
    if mode == "global" {
        names.push("GLOBAL".into());
    }
    names.extend(order.iter().cloned());
    // Groups missing from the order (e.g. from providers) go last, by name.
    let mut rest: Vec<&String> = proxies
        .iter()
        .filter(|(k, v)| v.get("all").is_some() && !names.contains(k) && k.as_str() != "GLOBAL")
        .map(|(k, _)| k)
        .collect();
    rest.sort();
    names.extend(rest.into_iter().cloned());
    let groups = names
        .iter()
        // VeNet's own fallback group is plumbing, not a user choice.
        .filter(|n| n.as_str() != crate::profile::AUTO_GROUP)
        .filter_map(|n| group(n))
        .collect();
    ProxiesView {
        mode: mode.to_string(),
        groups,
    }
}

pub async fn proxies(c: &Client, config: &str) -> anyhow::Result<ProxiesView> {
    let body = call(c, "GET", "/proxies", None, SHORT).await?;
    let v: Value = serde_json::from_str(&body).context("解析策略组失败")?;
    let map = v
        .get("proxies")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let mode = call(c, "GET", "/configs", None, SHORT)
        .await
        .ok()
        .and_then(|b| serde_json::from_str::<Value>(&b).ok())
        .and_then(|v| v.get("mode").and_then(Value::as_str).map(str::to_lowercase))
        .unwrap_or_else(|| "rule".into());
    Ok(shape(&map, &group_order(config), &mode))
}

pub async fn select(c: &Client, group: &str, name: &str) -> anyhow::Result<()> {
    let body = serde_json::json!({ "name": name }).to_string();
    call(
        c,
        "PUT",
        &format!("/proxies/{}", encode_segment(group)),
        Some(&body),
        SHORT,
    )
    .await?;
    tracing::info!("策略组 {group} 已切换到 {name}");
    Ok(())
}

fn delay_query() -> String {
    format!(
        "url={}&timeout={DELAY_TIMEOUT_MS}",
        encode_segment(DELAY_URL)
    )
}

fn test_timeout() -> Duration {
    Duration::from_millis(u64::from(DELAY_TIMEOUT_MS) + 3000)
}

/// Tests one node; `0` = failed / timed out.
pub async fn delay(c: &Client, name: &str) -> anyhow::Result<u32> {
    let path = format!("/proxies/{}/delay?{}", encode_segment(name), delay_query());
    let (status, body) = c
        .raw("GET", &path, None, test_timeout())
        .await
        .map_err(|e| {
            Coded::new(
                errcode::A_KERNEL_API,
                format!("访问内置内核控制接口失败：{e:#}"),
            )
        })?;
    if status != 200 {
        // 408 timeout / 503 unreachable: a failed test, not an API error.
        return Ok(0);
    }
    Ok(serde_json::from_str::<Value>(&body)
        .ok()
        .and_then(|v| v.get("delay").and_then(Value::as_u64))
        .unwrap_or(0) as u32)
}

/// Tests every member of a group at once; names missing from the result failed.
pub async fn group_delay(c: &Client, group: &str) -> anyhow::Result<HashMap<String, u32>> {
    let path = format!("/group/{}/delay?{}", encode_segment(group), delay_query());
    let body = call(c, "GET", &path, None, test_timeout()).await?;
    let v: Value = serde_json::from_str(&body).context("解析测速结果失败")?;
    Ok(v.as_object()
        .map(|m| {
            m.iter()
                .filter_map(|(k, d)| d.as_u64().map(|d| (k.clone(), d as u32)))
                .collect()
        })
        .unwrap_or_default())
}

pub async fn set_mode(c: &Client, mode: &str) -> anyhow::Result<()> {
    let body = serde_json::json!({ "mode": mode }).to_string();
    call(c, "PATCH", "/configs", Some(&body), SHORT).await?;
    Ok(())
}

#[derive(Debug, Clone, Serialize)]
pub struct Rule {
    #[serde(rename = "type")]
    pub kind: String,
    pub payload: String,
    pub proxy: String,
}

pub async fn rules(c: &Client) -> anyhow::Result<Vec<Rule>> {
    let body = call(c, "GET", "/rules", None, SHORT).await?;
    let v: Value = serde_json::from_str(&body).context("解析规则失败")?;
    let s = |r: &Value, k: &str| r.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    Ok(v.get("rules")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .map(|r| Rule {
                    kind: s(r, "type"),
                    payload: s(r, "payload"),
                    proxy: s(r, "proxy"),
                })
                .collect()
        })
        .unwrap_or_default())
}

#[derive(Debug, Clone, Serialize)]
pub struct Conn {
    pub id: String,
    pub network: String,
    /// `host:port` (domain when known, else IP).
    pub target: String,
    pub process: String,
    /// Outbound chain, outermost first (e.g. `["香港 01", "Proxy"]`).
    pub chains: Vec<String>,
    pub rule: String,
    pub upload: u64,
    pub download: u64,
    pub start: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ConnsView {
    pub upload_total: u64,
    pub download_total: u64,
    pub connections: Vec<Conn>,
}

pub fn shape_conns(v: &Value) -> ConnsView {
    let s = |r: Option<&Value>| r.and_then(Value::as_str).unwrap_or("").to_string();
    let n = |r: Option<&Value>| r.and_then(Value::as_u64).unwrap_or(0);
    let conns = v
        .get("connections")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .map(|c| {
                    let m = c.get("metadata");
                    let host = s(m.and_then(|m| m.get("host")));
                    let ip = s(m.and_then(|m| m.get("destinationIP")));
                    let port = s(m.and_then(|m| m.get("destinationPort")));
                    let proc_path = s(m.and_then(|m| m.get("processPath")));
                    let process = s(m.and_then(|m| m.get("process")));
                    let rule = s(c.get("rule"));
                    let payload = s(c.get("rulePayload"));
                    Conn {
                        id: s(c.get("id")),
                        network: s(m.and_then(|m| m.get("network"))),
                        target: format!("{}:{port}", if host.is_empty() { ip } else { host }),
                        process: if process.is_empty() {
                            proc_path
                                .rsplit(['\\', '/'])
                                .next()
                                .unwrap_or("")
                                .to_string()
                        } else {
                            process
                        },
                        chains: c
                            .get("chains")
                            .and_then(Value::as_array)
                            .map(|a| {
                                a.iter()
                                    .filter_map(Value::as_str)
                                    .map(String::from)
                                    .collect()
                            })
                            .unwrap_or_default(),
                        rule: if payload.is_empty() {
                            rule
                        } else {
                            format!("{rule}({payload})")
                        },
                        upload: n(c.get("upload")),
                        download: n(c.get("download")),
                        start: s(c.get("start")),
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    ConnsView {
        upload_total: n(v.get("uploadTotal")),
        download_total: n(v.get("downloadTotal")),
        connections: conns,
    }
}

pub async fn connections(c: &Client) -> anyhow::Result<ConnsView> {
    let body = call(c, "GET", "/connections", None, SHORT).await?;
    let v: Value = serde_json::from_str(&body).context("解析连接列表失败")?;
    Ok(shape_conns(&v))
}

/// Closes one connection, or all of them when `id` is `None`.
pub async fn close(c: &Client, id: Option<&str>) -> anyhow::Result<()> {
    let path = match id {
        Some(id) => format!("/connections/{}", encode_segment(id)),
        None => "/connections".into(),
    };
    call(c, "DELETE", &path, None, SHORT).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shapes_groups_in_config_order() {
        let proxies: serde_json::Map<String, Value> = serde_json::from_str(
            r#"{
            "GLOBAL": {"type":"Selector","now":"Proxy","all":["Proxy","Auto","DIRECT"]},
            "Proxy":  {"type":"Selector","now":"n1","all":["n1","n2","Auto","VeNet-Auto"]},
            "Auto":   {"type":"URLTest","now":"n2","all":["n1","n2"]},
            "VeNet-Auto": {"type":"Fallback","now":"VeNet-Core","all":["VeNet-Core","DIRECT"]},
            "n1": {"type":"Shadowsocks","udp":true,"history":[{"delay":120},{"delay":95}]},
            "n2": {"type":"Vmess","udp":false,"history":[]},
            "DIRECT": {"type":"Direct"}
        }"#,
        )
        .unwrap();
        let order = vec!["Proxy".to_string(), "Auto".into(), "VeNet-Auto".into()];
        let v = shape(&proxies, &order, "rule");
        let names: Vec<&str> = v.groups.iter().map(|g| g.name.as_str()).collect();
        assert_eq!(names, ["Proxy", "Auto"]);
        let p = &v.groups[0];
        assert!(p.selectable);
        assert_eq!(p.members[0].delay, Some(95));
        assert_eq!(p.members[1].delay, None);
        assert_eq!(p.members[2].now.as_deref(), Some("n2"));
        assert!(!v.groups[1].selectable);
        let g = shape(&proxies, &order, "global");
        assert_eq!(g.groups[0].name, "GLOBAL");
    }

    /// Against the real mihomo: own pipe and port, no nodes (DIRECT / REJECT only).
    #[tokio::test]
    async fn live_panel_roundtrip() {
        if crate::kernel::find_exe().is_none() {
            return;
        }
        let pid = std::process::id();
        let pipe = format!(r"\\.\pipe\venet-mihomo-test-{pid}");
        let cfg = [
            "mixed-port: 17892".to_string(),
            "bind-address: 127.0.0.1".into(),
            format!("external-controller-pipe: '{pipe}'"),
            "secret: t".into(),
            "mode: rule".into(),
            "proxy-groups:".into(),
            "  - {name: G, type: select, proxies: [DIRECT, REJECT]}".into(),
            "rules:".into(),
            "  - DOMAIN,example.com,REJECT".into(),
            "  - MATCH,G".into(),
        ]
        .join("\n");
        let dir = std::env::temp_dir().join(format!("venet-panel-{pid}"));
        let k = crate::kernel::Kernel::with_dir(dir.clone());
        k.ensure(&cfg).await.map_err(|e| format!("{e:?}")).unwrap();
        let c = Client::pipe(&pipe, "t");
        // The pipe appears shortly after start.
        let mut view = None;
        for _ in 0..30 {
            if let Ok(v) = proxies(&c, &cfg).await {
                view = Some(v);
                break;
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
        let view = view.expect("controller did not come up");
        assert_eq!(view.groups[0].name, "G");
        assert_eq!(view.groups[0].now.as_deref(), Some("DIRECT"));
        select(&c, "G", "REJECT").await.unwrap();
        assert_eq!(
            proxies(&c, &cfg).await.unwrap().groups[0].now.as_deref(),
            Some("REJECT")
        );
        set_mode(&c, "global").await.unwrap();
        assert_eq!(proxies(&c, &cfg).await.unwrap().mode, "global");
        let r = rules(&c).await.unwrap();
        assert_eq!(r[0].payload, "example.com");
        assert!(connections(&c).await.is_ok());
        close(&c, None).await.unwrap();
        k.stop().await;
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn shapes_connections() {
        let v: Value = serde_json::from_str(
            r#"{"downloadTotal":10,"uploadTotal":5,"connections":[
            {"id":"c1","upload":1,"download":2,"start":"2026-11-29T00:00:00Z",
             "chains":["n1","Proxy"],"rule":"DomainSuffix","rulePayload":"google.com",
             "metadata":{"network":"tcp","host":"www.google.com","destinationIP":"1.2.3.4",
                         "destinationPort":"443","processPath":"C:\\Apps\\chrome.exe"}}]}"#,
        )
        .unwrap();
        let c = shape_conns(&v);
        assert_eq!(c.download_total, 10);
        let x = &c.connections[0];
        assert_eq!(x.target, "www.google.com:443");
        assert_eq!(x.process, "chrome.exe");
        assert_eq!(x.rule, "DomainSuffix(google.com)");
    }
}
