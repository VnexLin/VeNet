//! Builds the config the bundled mihomo runs from a subscription profile
//! (a Clash/mihomo YAML) plus VeNet's own settings.
//!
//! The profile keeps its proxies, groups and rules. VeNet decides everything
//! about how mihomo listens and how it reaches VeNet:
//! - listeners: one mixed port (HTTP + SOCKS5), LAN access on/off;
//! - controller: a named pipe with a random secret (never a TCP port);
//! - mode (rule / global / direct), TUN on/off, optional DNS override;
//! - bandwidth bonding: traffic that would leave DIRECT goes to `VeNet-Auto`,
//!   a fallback group of VeNet's SOCKS5 entry and DIRECT, so mihomo keeps
//!   working when VeNet's entry is down. Optionally the connections to proxy
//!   nodes are dialled through VeNet too (`dialer-proxy`);
//! - `PROCESS-NAME,venet-core.exe,DIRECT` keeps VeNet's own traffic out of loops.
//!
//! Pure function of its inputs, so it is unit-tested without running mihomo.

use anyhow::{Context as _, bail};
use serde::{Deserialize, Serialize};
use serde_yaml::{Mapping, Value};

pub const CORE_PROXY: &str = "VeNet-Core";
pub const AUTO_GROUP: &str = "VeNet-Auto";
const DIRECT: &str = "DIRECT";
const HEALTH_URL: &str = crate::clash_script::HEALTH_URL;

/// mihomo routing mode (`mode:`), switchable at runtime.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ProxyMode {
    #[default]
    Rule,
    Global,
    Direct,
}

impl ProxyMode {
    pub fn as_str(self) -> &'static str {
        match self {
            ProxyMode::Rule => "rule",
            ProxyMode::Global => "global",
            ProxyMode::Direct => "direct",
        }
    }
}

/// DNS settings that replace the profile's `dns:` (and `hosts:`) when enabled.
/// Mirrors mihomo's options (all present in v1.19.34); list fields are kept
/// as entered, `key=value1;value2` entries for the policy and hosts maps.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DnsOverride {
    #[serde(default)]
    pub enabled: bool,
    /// `listen`, e.g. `:53` or `127.0.0.1:1053`; empty = not set.
    #[serde(default)]
    pub listen: String,
    /// `fake-ip` or `redir-host`.
    #[serde(default = "default_enhanced_mode")]
    pub enhanced_mode: String,
    #[serde(default = "default_fake_range")]
    pub fake_ip_range: String,
    /// Empty = not set.
    #[serde(default)]
    pub fake_ip_range6: String,
    /// `blacklist`, `whitelist` or `rule`.
    #[serde(default = "default_filter_mode")]
    pub fake_ip_filter_mode: String,
    #[serde(default)]
    pub ipv6: bool,
    #[serde(default)]
    pub prefer_h3: bool,
    #[serde(default)]
    pub respect_rules: bool,
    #[serde(default = "default_true")]
    pub use_hosts: bool,
    #[serde(default = "default_true")]
    pub use_system_hosts: bool,
    #[serde(default)]
    pub direct_nameserver_follow_policy: bool,
    /// Plain DNS used to resolve the DoH/DoT hosts below.
    #[serde(default = "default_bootstrap")]
    pub default_nameservers: Vec<String>,
    #[serde(default = "default_nameservers")]
    pub nameservers: Vec<String>,
    #[serde(default)]
    pub fallback: Vec<String>,
    /// Only for resolving proxy node domains.
    #[serde(default)]
    pub proxy_server_nameservers: Vec<String>,
    /// For DIRECT connections (`system` allowed).
    #[serde(default)]
    pub direct_nameservers: Vec<String>,
    #[serde(default = "default_fake_filter")]
    pub fake_ip_filter: Vec<String>,
    /// `domain=server1;server2`
    #[serde(default)]
    pub nameserver_policy: Vec<String>,
    #[serde(default = "default_true")]
    pub fallback_geoip: bool,
    #[serde(default = "default_geoip_code")]
    pub fallback_geoip_code: String,
    #[serde(default)]
    pub fallback_ipcidr: Vec<String>,
    #[serde(default)]
    pub fallback_domain: Vec<String>,
    /// `domain=ip` or `domain=ip1;ip2` or `domain=other.domain`
    #[serde(default)]
    pub hosts: Vec<String>,
}

fn default_true() -> bool {
    true
}
fn default_enhanced_mode() -> String {
    "fake-ip".into()
}
fn default_fake_range() -> String {
    "198.18.0.1/16".into()
}
fn default_filter_mode() -> String {
    "blacklist".into()
}
fn default_geoip_code() -> String {
    "CN".into()
}
fn default_nameservers() -> Vec<String> {
    vec![
        "https://doh.pub/dns-query".into(),
        "https://dns.alidns.com/dns-query".into(),
    ]
}
fn default_bootstrap() -> Vec<String> {
    vec!["223.5.5.5".into(), "119.29.29.29".into()]
}
fn default_fake_filter() -> Vec<String> {
    [
        "*.lan",
        "*.local",
        "*.arpa",
        "time.*.com",
        "ntp.*.com",
        "+.market.xiaomi.com",
        "localhost.ptlogin2.qq.com",
        "*.msftncsi.com",
        "www.msftconnecttest.com",
    ]
    .into_iter()
    .map(String::from)
    .collect()
}

impl Default for DnsOverride {
    fn default() -> Self {
        Self {
            enabled: false,
            listen: String::new(),
            enhanced_mode: default_enhanced_mode(),
            fake_ip_range: default_fake_range(),
            fake_ip_range6: String::new(),
            fake_ip_filter_mode: default_filter_mode(),
            ipv6: false,
            prefer_h3: false,
            respect_rules: false,
            use_hosts: true,
            use_system_hosts: true,
            direct_nameserver_follow_policy: false,
            default_nameservers: default_bootstrap(),
            nameservers: default_nameservers(),
            fallback: Vec::new(),
            proxy_server_nameservers: Vec::new(),
            direct_nameservers: Vec::new(),
            fake_ip_filter: default_fake_filter(),
            nameserver_policy: Vec::new(),
            fallback_geoip: true,
            fallback_geoip_code: default_geoip_code(),
            fallback_ipcidr: Vec::new(),
            fallback_domain: Vec::new(),
            hosts: Vec::new(),
        }
    }
}

/// `key=a;b` lines → mapping; a single value stays a string. Errors name the line.
fn kv_map(lines: &[String], what: &str) -> anyhow::Result<Mapping> {
    let mut m = Mapping::new();
    for l in lines.iter().map(|l| l.trim()).filter(|l| !l.is_empty()) {
        let (k, v) = l
            .split_once('=')
            .ok_or_else(|| anyhow::anyhow!("{what}格式应为 域名=值1;值2：{l}"))?;
        let vals: Vec<String> = v
            .split(';')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        if k.trim().is_empty() || vals.is_empty() {
            anyhow::bail!("{what}格式应为 域名=值1;值2：{l}");
        }
        let v = if vals.len() == 1 {
            key(&vals[0])
        } else {
            seq_of(&vals)
        };
        m.insert(key(k.trim()), v);
    }
    Ok(m)
}

impl DnsOverride {
    /// The `dns:` section and, when hosts are given, the top-level `hosts:`.
    pub fn to_yaml(&self) -> anyhow::Result<(Mapping, Option<Mapping>)> {
        let d = self;
        let mut dns = Mapping::new();
        let b = |v: bool| Value::Bool(v);
        dns.insert(key("enable"), b(true));
        if !d.listen.trim().is_empty() {
            dns.insert(key("listen"), key(d.listen.trim()));
        }
        dns.insert(key("ipv6"), b(d.ipv6));
        dns.insert(key("prefer-h3"), b(d.prefer_h3));
        dns.insert(key("respect-rules"), b(d.respect_rules));
        dns.insert(key("use-hosts"), b(d.use_hosts));
        dns.insert(key("use-system-hosts"), b(d.use_system_hosts));
        dns.insert(
            key("direct-nameserver-follow-policy"),
            b(d.direct_nameserver_follow_policy),
        );
        dns.insert(key("enhanced-mode"), key(&d.enhanced_mode));
        if d.enhanced_mode == "fake-ip" {
            dns.insert(key("fake-ip-range"), key(d.fake_ip_range.trim()));
            if !d.fake_ip_range6.trim().is_empty() {
                dns.insert(key("fake-ip-range6"), key(d.fake_ip_range6.trim()));
            }
            dns.insert(key("fake-ip-filter-mode"), key(&d.fake_ip_filter_mode));
            if !d.fake_ip_filter.is_empty() {
                dns.insert(key("fake-ip-filter"), seq_of(&d.fake_ip_filter));
            }
        }
        let list = |dns: &mut Mapping, k: &str, v: &[String]| {
            if !v.is_empty() {
                dns.insert(key(k), seq_of(v));
            }
        };
        list(&mut dns, "default-nameserver", &d.default_nameservers);
        list(&mut dns, "nameserver", &d.nameservers);
        list(&mut dns, "fallback", &d.fallback);
        list(
            &mut dns,
            "proxy-server-nameserver",
            &d.proxy_server_nameservers,
        );
        list(&mut dns, "direct-nameserver", &d.direct_nameservers);
        let policy = kv_map(&d.nameserver_policy, "域名服务器策略")?;
        if !policy.is_empty() {
            dns.insert(key("nameserver-policy"), Value::Mapping(policy));
        }
        if !d.fallback.is_empty() {
            let mut ff = Mapping::new();
            ff.insert(key("geoip"), b(d.fallback_geoip));
            ff.insert(key("geoip-code"), key(d.fallback_geoip_code.trim()));
            if !d.fallback_ipcidr.is_empty() {
                ff.insert(key("ipcidr"), seq_of(&d.fallback_ipcidr));
            }
            if !d.fallback_domain.is_empty() {
                ff.insert(key("domain"), seq_of(&d.fallback_domain));
            }
            dns.insert(key("fallback-filter"), Value::Mapping(ff));
        }
        let hosts = kv_map(&d.hosts, "Hosts ")?;
        Ok((dns, (!hosts.is_empty()).then_some(hosts)))
    }
}

/// Everything VeNet decides; see the module docs.
#[derive(Debug, Clone)]
pub struct BuildOptions<'a> {
    pub mixed_port: u16,
    pub allow_lan: bool,
    pub mode: ProxyMode,
    pub tun: bool,
    pub dns: &'a DnsOverride,
    /// Named pipe for the controller, e.g. `\\.\pipe\venet-mihomo`.
    pub controller_pipe: &'a str,
    pub secret: &'a str,
    /// VeNet's mixed entry port (SOCKS5 used by mihomo).
    pub venet_port: u16,
    /// DIRECT traffic goes through VeNet's bonding.
    pub bond_direct: bool,
    /// Connections to proxy nodes go through VeNet's bonding too.
    pub bond_nodes: bool,
}

/// Keys VeNet always sets itself; the profile's values are dropped.
const OWNED_KEYS: &[&str] = &[
    "port",
    "socks-port",
    "redir-port",
    "tproxy-port",
    "mixed-port",
    "allow-lan",
    "bind-address",
    "lan-allowed-ips",
    "lan-disallowed-ips",
    "authentication",
    "skip-auth-prefixes",
    "external-controller",
    "external-controller-tls",
    "external-controller-unix",
    "external-controller-pipe",
    "external-controller-cors",
    "external-ui",
    "external-ui-url",
    "external-ui-name",
    "secret",
    "mode",
    "tun",
    "listeners",
    "interface-name",
    "routing-mark",
];

fn key(s: &str) -> Value {
    Value::String(s.to_string())
}

fn seq_of(items: &[String]) -> Value {
    Value::Sequence(items.iter().map(|s| key(s)).collect())
}

/// Parses a profile into a mapping. Empty text = empty profile (DIRECT only).
pub fn parse_profile(text: &str) -> anyhow::Result<Mapping> {
    if text.trim().is_empty() {
        return Ok(Mapping::new());
    }
    match serde_yaml::from_str::<Value>(text).context("订阅配置不是有效的 YAML")? {
        Value::Mapping(m) => Ok(m),
        Value::Null => Ok(Mapping::new()),
        _ => bail!("订阅配置的顶层必须是键值对（Clash / mihomo 配置格式）"),
    }
}

/// Replaces the policy in a rule line (`TYPE,payload,POLICY[,options]`).
/// `MATCH,POLICY` has no payload; logical rules (`AND,((...)),POLICY`)
/// keep their nested part intact because only the policy field is touched.
fn rewrite_rule(rule: &str, from: &str, to: &str) -> String {
    // The policy is the last field unless the last one is an option.
    const OPTIONS: &[&str] = &["no-resolve", "src"];
    let parts: Vec<&str> = rule.rsplitn(3, ',').collect();
    // rsplitn gives [last, second last, rest]
    let (policy_idx, policy) = match parts.as_slice() {
        [last, prev, ..] if OPTIONS.contains(&last.trim()) => (1, *prev),
        [last, ..] => (0, *last),
        [] => return rule.to_string(),
    };
    if policy.trim() != from {
        return rule.to_string();
    }
    let mut parts: Vec<String> = parts.iter().map(|s| s.to_string()).collect();
    parts[policy_idx] = to.to_string();
    parts.reverse();
    parts.join(",")
}

fn rewrite_rules(v: &mut Value, from: &str, to: &str) {
    if let Value::Sequence(rules) = v {
        for r in rules.iter_mut() {
            if let Value::String(s) = r {
                *s = rewrite_rule(s, from, to);
            }
        }
    }
}

/// Builds mihomo's config YAML.
pub fn build(profile: &str, o: &BuildOptions) -> anyhow::Result<String> {
    let mut m = parse_profile(profile)?;
    for k in OWNED_KEYS {
        m.remove(*k);
    }

    m.insert(key("mixed-port"), Value::from(o.mixed_port));
    m.insert(key("allow-lan"), Value::Bool(o.allow_lan));
    m.insert(
        key("bind-address"),
        key(if o.allow_lan { "*" } else { "127.0.0.1" }),
    );
    m.insert(key("mode"), key(o.mode.as_str()));
    m.insert(key("external-controller-pipe"), key(o.controller_pipe));
    m.insert(key("secret"), key(o.secret));
    if !m.contains_key("log-level") {
        m.insert(key("log-level"), key("info"));
    }
    // Keep node selections and fake-ip mappings across restarts (cache.db).
    let mut prof = match m.remove("profile") {
        Some(Value::Mapping(p)) => p,
        _ => Mapping::new(),
    };
    prof.insert(key("store-selected"), Value::Bool(true));
    if !prof.contains_key("store-fake-ip") {
        prof.insert(key("store-fake-ip"), Value::Bool(true));
    }
    m.insert(key("profile"), Value::Mapping(prof));
    // PROCESS-NAME rules (ours and the profile's) need process lookup.
    m.insert(key("find-process-mode"), key("strict"));

    let mut tun = Mapping::new();
    tun.insert(key("enable"), Value::Bool(o.tun));
    tun.insert(key("stack"), key("mixed"));
    tun.insert(key("auto-route"), Value::Bool(true));
    tun.insert(key("auto-detect-interface"), Value::Bool(true));
    tun.insert(key("dns-hijack"), seq_of(&["any:53".into()]));
    m.insert(key("tun"), Value::Mapping(tun));

    if o.dns.enabled {
        let (dns, hosts) = o.dns.to_yaml()?;
        m.insert(key("dns"), Value::Mapping(dns));
        if let Some(h) = hosts {
            m.insert(key("hosts"), Value::Mapping(h));
        }
    } else if o.tun && !m.contains_key("dns") {
        // TUN hijacks port 53, so mihomo must answer DNS itself.
        let mut dns = Mapping::new();
        dns.insert(key("enable"), Value::Bool(true));
        dns.insert(key("enhanced-mode"), key("fake-ip"));
        dns.insert(key("default-nameserver"), seq_of(&default_bootstrap()));
        dns.insert(key("nameserver"), seq_of(&default_nameservers()));
        m.insert(key("dns"), Value::Mapping(dns));
    }

    let mut proxies = match m.remove("proxies") {
        Some(Value::Sequence(s)) => s,
        _ => Vec::new(),
    };
    let mut groups = match m.remove("proxy-groups") {
        Some(Value::Sequence(s)) => s,
        _ => Vec::new(),
    };
    let mut rules = m.remove("rules").unwrap_or(Value::Sequence(Vec::new()));
    if !rules.is_sequence() {
        rules = Value::Sequence(Vec::new());
    }

    // Drop anything left from an earlier VeNet run (re-applying is idempotent).
    let guard = format!("PROCESS-NAME,{},DIRECT", venet_common::CORE_EXE_NAME);
    proxies.retain(|p| p.get("name").and_then(Value::as_str) != Some(CORE_PROXY));
    groups.retain(|g| g.get("name").and_then(Value::as_str) != Some(AUTO_GROUP));
    if let Value::Sequence(r) = &mut rules {
        r.retain(|x| x.as_str() != Some(guard.as_str()));
    }
    for p in proxies.iter_mut() {
        if let Value::Mapping(pm) = p
            && pm.get("dialer-proxy").and_then(Value::as_str) == Some(CORE_PROXY)
        {
            pm.remove("dialer-proxy");
        }
    }

    if o.bond_direct || o.bond_nodes {
        if o.bond_nodes {
            for p in proxies.iter_mut() {
                if let Value::Mapping(pm) = p
                    && !pm.contains_key("dialer-proxy")
                {
                    pm.insert(key("dialer-proxy"), key(CORE_PROXY));
                }
            }
        }
        let mut core = Mapping::new();
        core.insert(key("name"), key(CORE_PROXY));
        core.insert(key("type"), key("socks5"));
        core.insert(key("server"), key("127.0.0.1"));
        core.insert(key("port"), Value::from(o.venet_port));
        core.insert(key("udp"), Value::Bool(true));
        proxies.push(Value::Mapping(core));
    }
    if o.bond_direct {
        let mut auto = Mapping::new();
        auto.insert(key("name"), key(AUTO_GROUP));
        auto.insert(key("type"), key("fallback"));
        auto.insert(key("proxies"), seq_of(&[CORE_PROXY.into(), DIRECT.into()]));
        auto.insert(key("url"), key(HEALTH_URL));
        auto.insert(key("interval"), Value::from(10));
        // Group members and rules: DIRECT → VeNet-Auto.
        for g in groups.iter_mut() {
            if let Some(Value::Sequence(members)) = g.get_mut("proxies") {
                for mem in members.iter_mut() {
                    if mem.as_str() == Some(DIRECT) {
                        *mem = key(AUTO_GROUP);
                    }
                }
            }
        }
        rewrite_rules(&mut rules, DIRECT, AUTO_GROUP);
        if let Some(Value::Mapping(subs)) = m.get_mut("sub-rules") {
            for (_, v) in subs.iter_mut() {
                rewrite_rules(v, DIRECT, AUTO_GROUP);
            }
        }
        groups.push(Value::Mapping(auto));
        // An empty profile: everything goes through VeNet.
        if rules.as_sequence().is_some_and(|r| r.is_empty()) {
            rules = Value::Sequence(vec![key(&format!("MATCH,{AUTO_GROUP}"))]);
        }
    }

    // VeNet's own traffic must never come back into mihomo.
    if let Value::Sequence(r) = &mut rules {
        r.insert(0, key(&guard));
    }

    m.insert(key("proxies"), Value::Sequence(proxies));
    m.insert(key("proxy-groups"), Value::Sequence(groups));
    m.insert(key("rules"), rules);
    serde_yaml::to_string(&Value::Mapping(m)).context("生成 mihomo 配置失败")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opts(dns: &DnsOverride) -> BuildOptions<'_> {
        BuildOptions {
            mixed_port: 7890,
            allow_lan: false,
            mode: ProxyMode::Rule,
            tun: false,
            dns,
            controller_pipe: r"\\.\pipe\venet-mihomo",
            secret: "s3cret",
            venet_port: 10823,
            bond_direct: true,
            bond_nodes: false,
        }
    }

    const PROFILE: &str = r#"
port: 7891
external-controller: 0.0.0.0:9090
secret: theirs
mode: global
proxies:
  - {name: node1, type: ss, server: 1.2.3.4, port: 443, cipher: aes-128-gcm, password: x}
proxy-groups:
  - {name: Proxy, type: select, proxies: [node1, DIRECT]}
rules:
  - DOMAIN-SUFFIX,cn,DIRECT
  - IP-CIDR,10.0.0.0/8,DIRECT,no-resolve
  - AND,((DOMAIN,a.com),(NETWORK,UDP)),DIRECT
  - DOMAIN,google.com,Proxy
  - MATCH,DIRECT
"#;

    fn built(o: &BuildOptions) -> Mapping {
        match serde_yaml::from_str::<Value>(&build(PROFILE, o).unwrap()).unwrap() {
            Value::Mapping(m) => m,
            _ => panic!(),
        }
    }

    fn rules(m: &Mapping) -> Vec<String> {
        m["rules"]
            .as_sequence()
            .unwrap()
            .iter()
            .map(|r| r.as_str().unwrap().to_string())
            .collect()
    }

    #[test]
    fn owned_settings_replace_profile() {
        let dns = DnsOverride::default();
        let m = built(&opts(&dns));
        assert!(!m.contains_key("port") && !m.contains_key("external-controller"));
        assert_eq!(m["mixed-port"].as_u64(), Some(7890));
        assert_eq!(m["secret"].as_str(), Some("s3cret"));
        assert_eq!(m["mode"].as_str(), Some("rule"));
        assert_eq!(m["bind-address"].as_str(), Some("127.0.0.1"));
        assert_eq!(m["allow-lan"].as_bool(), Some(false));
        assert_eq!(m["tun"]["enable"].as_bool(), Some(false));
    }

    #[test]
    fn direct_goes_to_venet() {
        let dns = DnsOverride::default();
        let m = built(&opts(&dns));
        assert_eq!(
            rules(&m),
            vec![
                "PROCESS-NAME,venet-core.exe,DIRECT",
                "DOMAIN-SUFFIX,cn,VeNet-Auto",
                "IP-CIDR,10.0.0.0/8,VeNet-Auto,no-resolve",
                "AND,((DOMAIN,a.com),(NETWORK,UDP)),VeNet-Auto",
                "DOMAIN,google.com,Proxy",
                "MATCH,VeNet-Auto",
            ]
        );
        let groups = m["proxy-groups"].as_sequence().unwrap();
        assert_eq!(groups[0]["proxies"][1].as_str(), Some("VeNet-Auto"));
        assert_eq!(groups[1]["name"].as_str(), Some("VeNet-Auto"));
        let proxies = m["proxies"].as_sequence().unwrap();
        assert_eq!(proxies.last().unwrap()["port"].as_u64(), Some(10823));
        assert!(proxies[0].get("dialer-proxy").is_none());
    }

    #[test]
    fn rebuilding_is_idempotent() {
        let dns = DnsOverride::default();
        let once = build(PROFILE, &opts(&dns)).unwrap();
        let twice = build(&once, &opts(&dns)).unwrap();
        // Same content (key order may differ).
        assert_eq!(
            parse_profile(&once).unwrap(),
            parse_profile(&twice).unwrap()
        );
        // Switching node bonding off again removes the dialer-proxy entries.
        let mut o = opts(&dns);
        o.bond_nodes = true;
        let with = build(PROFILE, &o).unwrap();
        let without = build(&with, &opts(&dns)).unwrap();
        assert!(!without.contains("dialer-proxy"));
    }

    #[test]
    fn options_lan_tun_dns_nodes() {
        let dns = DnsOverride {
            enabled: true,
            ..Default::default()
        };
        let mut o = opts(&dns);
        o.allow_lan = true;
        o.tun = true;
        o.bond_nodes = true;
        o.mode = ProxyMode::Direct;
        let m = built(&o);
        assert_eq!(m["bind-address"].as_str(), Some("*"));
        assert_eq!(m["tun"]["enable"].as_bool(), Some(true));
        assert_eq!(m["dns"]["enhanced-mode"].as_str(), Some("fake-ip"));
        assert_eq!(m["mode"].as_str(), Some("direct"));
        assert_eq!(m["proxies"][0]["dialer-proxy"].as_str(), Some("VeNet-Core"));
    }

    #[test]
    fn bonding_off_keeps_direct() {
        let dns = DnsOverride::default();
        let mut o = opts(&dns);
        o.bond_direct = false;
        let m = built(&o);
        assert!(rules(&m).contains(&"MATCH,DIRECT".to_string()));
        assert_eq!(m["proxies"].as_sequence().unwrap().len(), 1);
    }

    /// The real mihomo (debug builds find it in third_party) accepts the
    /// output. `-t` only parses and checks the config; nothing is started.
    #[test]
    fn mihomo_accepts_generated_config() {
        let Some(exe) = crate::kernel::find_exe() else {
            eprintln!("mihomo.exe not found, skipped");
            return;
        };
        let dns = DnsOverride {
            enabled: true,
            ..Default::default()
        };
        let mut o = opts(&dns);
        o.tun = true;
        o.bond_nodes = true;
        let dir = std::env::temp_dir().join(format!("venet-mihomo-t-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("config.yaml");
        std::fs::write(&file, build(PROFILE, &o).unwrap()).unwrap();
        let out = crate::kernel::test_config(&exe, &dir, &file).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(out.is_ok(), "{out:?}");
    }

    /// Every DNS override field, after rule edits + merge + script, accepted
    /// by the real mihomo.
    #[test]
    fn mihomo_accepts_full_dns_and_extension() {
        let Some(exe) = crate::kernel::find_exe() else {
            return;
        };
        let dns = DnsOverride {
            enabled: true,
            listen: "127.0.0.1:1053".into(),
            fake_ip_range6: "fdfe:dcba:9876::1/64".into(),
            fake_ip_filter_mode: "blacklist".into(),
            ipv6: true,
            prefer_h3: true,
            respect_rules: true,
            use_hosts: true,
            use_system_hosts: false,
            direct_nameserver_follow_policy: true,
            fallback: vec!["https://dns.google/dns-query".into()],
            proxy_server_nameservers: vec![
                "https://doh.pub/dns-query".into(),
                "tls://223.5.5.5".into(),
            ],
            direct_nameservers: vec!["system".into(), "223.6.6.6".into()],
            nameserver_policy: vec![
                "+.bing.com=223.5.5.5;223.6.6.6".into(),
                "+.cau.edu.cn=202.205.80.132".into(),
            ],
            fallback_ipcidr: vec!["240.0.0.0/4".into()],
            fallback_domain: vec!["+.google.com".into()],
            hosts: vec![
                "*.clash.dev=127.0.0.1".into(),
                "test.com=1.1.1.1;2.2.2.2".into(),
            ],
            ..Default::default()
        };
        let edits = crate::enhance::RuleEdits {
            prepend: vec!["DOMAIN-SUFFIX,edu.cn,DIRECT".into()],
            ..Default::default()
        };
        let ext = crate::enhance::Extension {
            merge: "append-rules: [\"DOMAIN,z.com,REJECT\"]\nunified-delay: true\n".into(),
            script: "function main(c) { c['tcp-concurrent'] = true; return c; }".into(),
        };
        let text = crate::enhance::enhance(PROFILE, &edits, &ext, "p").unwrap();
        let out = build(&text, &opts(&dns)).unwrap();
        let m = parse_profile(&out).unwrap();
        assert_eq!(
            m["dns"]["nameserver-policy"]["+.bing.com"][1].as_str(),
            Some("223.6.6.6")
        );
        assert_eq!(m["hosts"]["test.com"][0].as_str(), Some("1.1.1.1"));
        assert_eq!(m["tcp-concurrent"].as_bool(), Some(true));
        let rules: Vec<&str> = m["rules"]
            .as_sequence()
            .unwrap()
            .iter()
            .filter_map(|r| r.as_str())
            .collect();
        // Guard first, then the user's rule (its DIRECT is bonded too), MATCH last.
        assert_eq!(rules[1], "DOMAIN-SUFFIX,edu.cn,VeNet-Auto");
        assert_eq!(rules[rules.len() - 2], "DOMAIN,z.com,REJECT");
        let dir = std::env::temp_dir().join(format!("venet-mihomo-dns-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("config.yaml");
        std::fs::write(&file, &out).unwrap();
        let r = crate::kernel::test_config(&exe, &dir, &file).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(r.is_ok(), "{r:?}");
        // Bad policy lines are rejected with a clear message.
        let bad = DnsOverride {
            enabled: true,
            nameserver_policy: vec!["no-equals-sign".into()],
            ..Default::default()
        };
        assert!(
            bad.to_yaml()
                .unwrap_err()
                .to_string()
                .contains("域名服务器策略")
        );
    }

    #[test]
    fn empty_profile_routes_everything_to_venet() {
        let dns = DnsOverride::default();
        let out = build("", &opts(&dns)).unwrap();
        assert!(out.contains("MATCH,VeNet-Auto"));
        assert!(parse_profile("- a\n- b").is_err());
    }
}
