//! Subscriptions for the bundled mihomo: download (Clash / mihomo YAML),
//! store under `<data>\mihomo\profiles\<id>.yaml`, update, activate, delete.
//!
//! Downloads use the `clash.meta` User-Agent so providers return the Clash
//! format, and read the `subscription-userinfo` header (traffic / expiry).
//! Contents are validated as a Clash config before they replace anything.

use std::path::PathBuf;
use std::time::Duration;

use anyhow::Context as _;
use venet_common::errcode::{self, Coded};

use crate::adapters::AdapterManager;
use crate::config::{ProfileEntry, SubscriptionUsage};
use crate::conntrack::now_ms;

const USER_AGENT: &str = "clash.meta";
const MAX_SIZE: u64 = 16 * 1024 * 1024;

pub fn profiles_dir() -> PathBuf {
    crate::kernel::work_dir().join("profiles")
}

fn file_of(id: &str) -> PathBuf {
    profiles_dir().join(format!("{id}.yaml"))
}

fn new_id() -> anyhow::Result<String> {
    let mut buf = [0u8; 4];
    getrandom::fill(&mut buf).map_err(|e| anyhow::anyhow!("生成 ID 失败：{e}"))?;
    Ok(format!(
        "p{}",
        buf.iter().map(|b| format!("{b:02x}")).collect::<String>()
    ))
}

/// `upload=1; download=2; total=3; expire=4`
pub fn parse_userinfo(v: &str) -> SubscriptionUsage {
    let mut u = SubscriptionUsage::default();
    for part in v.split(';') {
        let Some((k, val)) = part.split_once('=') else {
            continue;
        };
        let n = val.trim().parse::<f64>().unwrap_or(0.0).max(0.0) as u64;
        match k.trim() {
            "upload" => u.upload = n,
            "download" => u.download = n,
            "total" => u.total = n,
            "expire" => u.expire = n,
            _ => {}
        }
    }
    u
}

/// Checks that `text` is a usable Clash/mihomo profile.
pub fn validate(text: &str) -> anyhow::Result<()> {
    let m = crate::profile::parse_profile(text).map_err(|e| {
        Coded::new(
            errcode::A_SUB_FORMAT,
            format!(
                "{e:#}。请确认使用的是 Clash / mihomo 格式的订阅链接（不是 v2ray / base64 节点列表）"
            ),
        )
    })?;
    let has = |k: &str| {
        m.get(k)
            .and_then(|v| v.as_sequence())
            .is_some_and(|s| !s.is_empty())
    };
    if !has("proxies") && !m.contains_key("proxy-providers") {
        return Err(Coded::new(
            errcode::A_SUB_FORMAT,
            "订阅里没有任何节点（proxies / proxy-providers 为空）",
        )
        .into());
    }
    Ok(())
}

/// Downloads a subscription. Returns (content, usage header, suggested name).
pub fn download(url: &str) -> anyhow::Result<(String, Option<SubscriptionUsage>, Option<String>)> {
    let parsed = url.trim();
    if !(parsed.starts_with("https://") || parsed.starts_with("http://")) {
        return Err(Coded::new(
            errcode::A_SUB_FORMAT,
            "订阅链接必须以 http:// 或 https:// 开头",
        )
        .into());
    }
    let agent = ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(30))
        .user_agent(USER_AGENT)
        .build();
    let resp = agent.get(parsed).call().map_err(|e| {
        Coded::new(
            errcode::A_SUB_DOWNLOAD,
            match e {
                ureq::Error::Status(code, _) => format!("下载订阅失败：服务器返回 HTTP {code}"),
                ureq::Error::Transport(t) => format!("下载订阅失败：{t}"),
            },
        )
    })?;
    let usage = resp.header("subscription-userinfo").map(parse_userinfo);
    // content-disposition: attachment; filename*=UTF-8''name.yaml
    let name = resp.header("content-disposition").and_then(|d| {
        let f = d
            .split("filename*=UTF-8''")
            .nth(1)
            .or_else(|| d.split("filename=").nth(1))?;
        let f = f.trim().trim_matches('"');
        let f = percent_decode(f);
        Some(
            f.trim_end_matches(".yaml")
                .trim_end_matches(".yml")
                .to_string(),
        )
    });
    let mut body = String::new();
    std::io::Read::read_to_string(
        &mut std::io::Read::take(resp.into_reader(), MAX_SIZE),
        &mut body,
    )
    .map_err(|e| Coded::new(errcode::A_SUB_DOWNLOAD, format!("读取订阅内容失败：{e}")))?;
    validate(&body)?;
    Ok((body, usage, name.filter(|n| !n.is_empty())))
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = b
            .get(i + 1..i + 3)
            .and_then(|h| std::str::from_utf8(h).ok())
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        if b[i] == b'%'
            && let Some(v) = hex
        {
            out.push(v);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn write_profile(id: &str, text: &str) -> anyhow::Result<()> {
    let dir = profiles_dir();
    std::fs::create_dir_all(&dir).with_context(|| format!("创建 {} 失败", dir.display()))?;
    let path = file_of(id);
    let tmp = path.with_extension("yaml.tmp");
    std::fs::write(&tmp, text).with_context(|| format!("写入 {} 失败", tmp.display()))?;
    std::fs::rename(&tmp, &path).with_context(|| format!("写入 {} 失败", path.display()))
}

/// Content of the active profile ("" when none).
pub fn active_text(active: Option<&str>) -> anyhow::Result<String> {
    let Some(id) = active else {
        return Ok(String::new());
    };
    std::fs::read_to_string(file_of(id))
        .with_context(|| format!("读取订阅文件 {} 失败", file_of(id).display()))
}

/// Adds a subscription by URL (downloaded now) or by pasted text.
pub fn add(
    m: &AdapterManager,
    name: &str,
    url: Option<&str>,
    text: Option<&str>,
) -> anyhow::Result<ProfileEntry> {
    let (content, usage, suggested) = match (url, text) {
        (Some(u), _) if !u.trim().is_empty() => download(u)?,
        (_, Some(t)) => {
            validate(t)?;
            (t.to_string(), None, None)
        }
        _ => {
            return Err(Coded::new(errcode::A_SUB_FORMAT, "请填写订阅链接，或粘贴配置内容").into());
        }
    };
    let id = new_id()?;
    write_profile(&id, &content)?;
    let entry = ProfileEntry {
        id: id.clone(),
        name: if name.trim().is_empty() {
            suggested.unwrap_or_else(|| "未命名订阅".into())
        } else {
            name.trim().to_string()
        },
        url: url.map(|u| u.trim().to_string()).filter(|u| !u.is_empty()),
        updated_ms: now_ms(),
        usage,
        update_hours: 24,
        rules: Default::default(),
    };
    let e = entry.clone();
    m.update_config(|c| {
        c.kernel.profiles.push(e);
        if c.kernel.active.is_none() {
            c.kernel.active = Some(id);
        }
    })?;
    tracing::info!(name = %entry.name, "已添加订阅");
    Ok(entry)
}

/// Re-downloads a URL subscription.
pub fn update(m: &AdapterManager, id: &str) -> anyhow::Result<ProfileEntry> {
    let entry = find(m, id)?;
    let url = entry.url.clone().ok_or_else(|| {
        Coded::new(
            errcode::A_SUB_NOT_FOUND,
            "这个配置是粘贴导入的，没有订阅链接可更新",
        )
    })?;
    let (content, usage, _) = download(&url)?;
    write_profile(id, &content)?;
    let mut updated = entry;
    updated.updated_ms = now_ms();
    if usage.is_some() {
        updated.usage = usage;
    }
    let u = updated.clone();
    m.update_config(|c| {
        if let Some(p) = c.kernel.profiles.iter_mut().find(|p| p.id == u.id) {
            *p = u;
        }
    })?;
    tracing::info!(name = %updated.name, "已更新订阅");
    Ok(updated)
}

fn find(m: &AdapterManager, id: &str) -> anyhow::Result<ProfileEntry> {
    m.config()
        .kernel
        .profiles
        .into_iter()
        .find(|p| p.id == id)
        .ok_or_else(|| Coded::new(errcode::A_SUB_NOT_FOUND, format!("找不到订阅 {id}")).into())
}

pub fn activate(m: &AdapterManager, id: &str) -> anyhow::Result<()> {
    find(m, id)?;
    m.update_config(|c| c.kernel.active = Some(id.to_string()))?;
    Ok(())
}

pub fn remove(m: &AdapterManager, id: &str) -> anyhow::Result<()> {
    let entry = find(m, id)?;
    m.update_config(|c| {
        c.kernel.profiles.retain(|p| p.id != id);
        if c.kernel.active.as_deref() == Some(id) {
            c.kernel.active = c.kernel.profiles.first().map(|p| p.id.clone());
        }
    })?;
    let _ = std::fs::remove_file(file_of(id));
    tracing::info!(name = %entry.name, "已删除订阅");
    Ok(())
}

/// Raw text of a subscription.
pub fn read(id: &str) -> anyhow::Result<String> {
    std::fs::read_to_string(file_of(id))
        .with_context(|| format!("读取订阅文件 {} 失败", file_of(id).display()))
}

/// Replaces a subscription's text after validating it. A URL subscription is
/// overwritten again by its next update (the rule edits are kept).
pub fn write_content(m: &AdapterManager, id: &str, text: &str) -> anyhow::Result<()> {
    find(m, id)?;
    validate(text)?;
    write_profile(id, text)?;
    m.update_config(|c| {
        if let Some(p) = c.kernel.profiles.iter_mut().find(|p| p.id == id) {
            p.updated_ms = now_ms();
        }
    })?;
    Ok(())
}

/// A rule line looks like `TYPE,payload,POLICY[,option]` or `MATCH,POLICY`.
pub fn check_rule(r: &str) -> anyhow::Result<()> {
    let parts: Vec<&str> = r.split(',').map(str::trim).collect();
    let ok = match parts.first().map(|t| t.to_ascii_uppercase()) {
        Some(t) if t == "MATCH" => parts.len() == 2 && !parts[1].is_empty(),
        Some(t) if !t.is_empty() => parts.len() >= 3 && parts.iter().all(|p| !p.is_empty()),
        _ => false,
    };
    if !ok {
        return Err(Coded::new(
            errcode::A_RULE_FORMAT,
            format!("规则格式应为 类型,内容,策略（或 MATCH,策略）：{r}"),
        )
        .into());
    }
    Ok(())
}

pub fn set_rules(
    m: &AdapterManager,
    id: &str,
    edits: crate::enhance::RuleEdits,
) -> anyhow::Result<()> {
    find(m, id)?;
    let clean = |v: Vec<String>| -> Vec<String> {
        v.into_iter()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect()
    };
    let edits = crate::enhance::RuleEdits {
        prepend: clean(edits.prepend),
        append: clean(edits.append),
        delete: clean(edits.delete),
    };
    for r in edits.prepend.iter().chain(&edits.append) {
        check_rule(r)?;
    }
    m.update_config(|c| {
        if let Some(p) = c.kernel.profiles.iter_mut().find(|p| p.id == id) {
            p.rules = edits;
        }
    })?;
    Ok(())
}

/// What the rule editor needs from a subscription.
#[derive(Debug, Clone, serde::Serialize)]
pub struct Outline {
    /// The subscription's own rules, before any edit.
    pub rules: Vec<String>,
    /// Policy names: groups, then nodes.
    pub groups: Vec<String>,
    pub proxies: Vec<String>,
    pub edits: crate::enhance::RuleEdits,
    pub is_remote: bool,
}

pub fn outline(m: &AdapterManager, id: &str) -> anyhow::Result<Outline> {
    let entry = find(m, id)?;
    let map = crate::profile::parse_profile(&read(id)?)?;
    let names = |k: &str| -> Vec<String> {
        map.get(k)
            .and_then(|v| v.as_sequence())
            .map(|s| {
                s.iter()
                    .filter_map(|x| x.get("name").and_then(|n| n.as_str()).map(String::from))
                    .collect()
            })
            .unwrap_or_default()
    };
    Ok(Outline {
        rules: map
            .get("rules")
            .and_then(|v| v.as_sequence())
            .map(|s| {
                s.iter()
                    .filter_map(|r| r.as_str().map(String::from))
                    .collect()
            })
            .unwrap_or_default(),
        groups: names("proxy-groups"),
        proxies: names("proxies"),
        edits: entry.rules,
        is_remote: entry.url.is_some(),
    })
}

/// Subscriptions whose auto-update interval has passed.
pub fn due(m: &AdapterManager) -> Vec<String> {
    let now = now_ms();
    m.config()
        .kernel
        .profiles
        .iter()
        .filter(|p| {
            p.url.is_some()
                && p.update_hours > 0
                && now.saturating_sub(p.updated_ms) >= u64::from(p.update_hours) * 3_600_000
        })
        .map(|p| p.id.clone())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn userinfo_header() {
        let u = parse_userinfo(
            "upload=455727941; download=6174315083; total=1073741824000; expire=1767196800",
        );
        assert_eq!(u.upload, 455727941);
        assert_eq!(u.total, 1073741824000);
        assert_eq!(u.expire, 1767196800);
        assert_eq!(parse_userinfo("garbage").total, 0);
    }

    #[test]
    fn validation() {
        assert!(validate("proxies:\n  - {name: a, type: ss, server: x, port: 1, cipher: aes-128-gcm, password: p}\n").is_ok());
        assert!(validate("rules:\n  - MATCH,DIRECT\n").is_err());
        // base64 node list, as v2ray-style subscriptions return.
        assert!(validate("c3M6Ly9ZV1Z6TFRFeU9DMW5ZMjA2Y0VCd").is_err());
    }

    #[test]
    fn rule_format() {
        assert!(check_rule("DOMAIN-SUFFIX,cn,DIRECT").is_ok());
        assert!(check_rule("IP-CIDR,10.0.0.0/8,DIRECT,no-resolve").is_ok());
        assert!(check_rule("MATCH,Proxy").is_ok());
        assert!(check_rule("DOMAIN,x.com").is_err());
        assert!(check_rule("MATCH,").is_err());
        assert!(check_rule(",x,y").is_err());
    }

    #[test]
    fn decode_names() {
        assert_eq!(percent_decode("%E6%9C%BA%E5%9C%BA.yaml"), "机场.yaml");
        assert_eq!(percent_decode("plain%2"), "plain%2");
    }
}
