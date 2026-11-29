//! User customisation of the bundled mihomo's config, applied in this order
//! (the same as Clash Verge Rev):
//!
//! 1. the subscription's **rule edits** (`prepend` / `append` / `delete`);
//! 2. the **global extension config** (Merge YAML): `prepend-rules`,
//!    `append-rules`, `prepend-proxies`, `append-proxies`,
//!    `prepend-proxy-groups`, `append-proxy-groups`; any other key is merged
//!    into the config (mappings recursively, everything else replaced);
//! 3. the **global extension script**: JavaScript `function main(config,
//!    profileName) { ...; return config; }`, run by boa (pure Rust, no file
//!    or network access, loop and recursion limits).
//!
//! VeNet's own settings (ports, controller, TUN, DNS override, routing DIRECT
//! into VeNet) are applied afterwards by `profile::build`, so they always win.

use std::path::PathBuf;

use anyhow::{Context as _, bail};
use serde::{Deserialize, Serialize};
use serde_yaml::{Mapping, Value};

/// Rule edits of one subscription.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct RuleEdits {
    /// Inserted before the subscription's rules, in this order.
    #[serde(default)]
    pub prepend: Vec<String>,
    /// Inserted after them (before a trailing `MATCH`, which must stay last).
    #[serde(default)]
    pub append: Vec<String>,
    /// Subscription rules to drop (exact text).
    #[serde(default)]
    pub delete: Vec<String>,
}

impl RuleEdits {
    pub fn is_empty(&self) -> bool {
        self.prepend.is_empty() && self.append.is_empty() && self.delete.is_empty()
    }
}

/// Global extension config (YAML) and script (JS), kept as files the user edits.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct Extension {
    pub merge: String,
    pub script: String,
}

pub const MERGE_TEMPLATE: &str = "\
# 全局扩展配置（对所有订阅生效），格式与 Clash Verge 的 Merge 相同。
# prepend-rules / append-rules：在规则前后插入；
# prepend-proxies / append-proxies、prepend-proxy-groups / append-proxy-groups：插入节点和策略组；
# 其他键会合并进最终配置（键值对逐层合并，其余直接替换）。
# 端口、控制接口、TUN、DNS 覆写由 VeNet 设置，这里写了也会被覆盖。

prepend-rules: []

append-rules: []
";

pub const SCRIPT_TEMPLATE: &str = "\
// 全局扩展脚本（对所有订阅生效），与 Clash Verge 的全局扩展脚本相同。
// config 是解析后的配置对象，profileName 是当前订阅名称；返回修改后的 config。
// 没有文件和网络访问；console.log 可用但不输出。
function main(config, profileName) {
  return config;
}
";

fn ext_dir() -> PathBuf {
    crate::kernel::work_dir().join("extend")
}

/// Current extension; missing files give the templates.
pub fn load_extension() -> anyhow::Result<Extension> {
    let read = |name: &str, default: &str| -> anyhow::Result<String> {
        let p = ext_dir().join(name);
        match std::fs::read_to_string(&p) {
            Ok(t) => Ok(t),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(default.to_string()),
            Err(e) => Err(e).with_context(|| format!("读取 {} 失败", p.display())),
        }
    };
    Ok(Extension {
        merge: read("merge.yaml", MERGE_TEMPLATE)?,
        script: read("script.js", SCRIPT_TEMPLATE)?,
    })
}

pub fn save_extension(ext: &Extension) -> anyhow::Result<()> {
    let dir = ext_dir();
    std::fs::create_dir_all(&dir).with_context(|| format!("创建 {} 失败", dir.display()))?;
    for (name, text) in [("merge.yaml", &ext.merge), ("script.js", &ext.script)] {
        let p = dir.join(name);
        std::fs::write(&p, text).with_context(|| format!("写入 {} 失败", p.display()))?;
    }
    Ok(())
}

fn seq(m: &mut Mapping, k: &str) -> Vec<Value> {
    match m.remove(k) {
        Some(Value::Sequence(s)) => s,
        _ => Vec::new(),
    }
}

fn is_match(r: &Value) -> bool {
    r.as_str()
        .is_some_and(|s| s.trim().to_ascii_uppercase().starts_with("MATCH,"))
}

/// Inserts `items` before a trailing `MATCH` rule (which must stay last).
fn append_before_match(rules: &mut Vec<Value>, items: Vec<Value>) {
    let at = if rules.last().is_some_and(is_match) {
        rules.len() - 1
    } else {
        rules.len()
    };
    rules.splice(at..at, items);
}

pub fn apply_rule_edits(m: &mut Mapping, e: &RuleEdits) {
    if e.is_empty() {
        return;
    }
    let mut rules = seq(m, "rules");
    rules.retain(|r| {
        r.as_str()
            .is_none_or(|s| !e.delete.iter().any(|d| d.trim() == s.trim()))
    });
    let pre: Vec<Value> = e.prepend.iter().map(|s| Value::String(s.clone())).collect();
    rules.splice(0..0, pre);
    append_before_match(
        &mut rules,
        e.append.iter().map(|s| Value::String(s.clone())).collect(),
    );
    m.insert("rules".into(), Value::Sequence(rules));
}

fn merge_value(base: &mut Value, over: Value) {
    match (base, over) {
        (Value::Mapping(b), Value::Mapping(o)) => {
            for (k, v) in o {
                match b.get_mut(&k) {
                    Some(slot) => merge_value(slot, v),
                    None => {
                        b.insert(k, v);
                    }
                }
            }
        }
        (slot, v) => *slot = v,
    }
}

pub fn apply_merge(m: &mut Mapping, merge: &str) -> anyhow::Result<()> {
    let mut over = match serde_yaml::from_str::<Value>(merge)
        .context("全局扩展配置不是有效的 YAML")?
    {
        Value::Mapping(o) => o,
        Value::Null => return Ok(()),
        _ => bail!("全局扩展配置的顶层必须是键值对"),
    };
    for (key, pre, app) in [
        ("rules", "prepend-rules", "append-rules"),
        ("proxies", "prepend-proxies", "append-proxies"),
        (
            "proxy-groups",
            "prepend-proxy-groups",
            "append-proxy-groups",
        ),
    ] {
        let p = seq(&mut over, pre);
        let a = seq(&mut over, app);
        if p.is_empty() && a.is_empty() {
            continue;
        }
        let mut cur = seq(m, key);
        cur.splice(0..0, p);
        if key == "rules" {
            append_before_match(&mut cur, a);
        } else {
            cur.extend(a);
        }
        m.insert(key.into(), Value::Sequence(cur));
    }
    let mut base = Value::Mapping(std::mem::take(m));
    merge_value(&mut base, Value::Mapping(over));
    if let Value::Mapping(b) = base {
        *m = b;
    }
    Ok(())
}

/// Whether the script is anything more than the untouched template.
fn script_is_noop(script: &str) -> bool {
    script.trim().is_empty() || script.trim() == SCRIPT_TEMPLATE.trim()
}

/// Runs `main(config, profileName)` and returns the new config.
pub fn run_script(m: Mapping, script: &str, profile_name: &str) -> anyhow::Result<Mapping> {
    use boa_engine::{Context, JsValue, Source, js_string};

    if script_is_noop(script) {
        return Ok(m);
    }
    let json = serde_json::to_value(Value::Mapping(m)).context("配置无法转换为 JSON")?;
    let mut ctx = Context::default();
    ctx.runtime_limits_mut()
        .set_loop_iteration_limit(10_000_000);
    ctx.runtime_limits_mut().set_recursion_limit(2_000);
    let js = |e: boa_engine::JsError| anyhow::anyhow!("{e}");
    ctx.eval(Source::from_bytes(
        "var console = { log() {}, info() {}, warn() {}, error() {}, debug() {} };",
    ))
    .map_err(js)?;
    ctx.eval(Source::from_bytes(script))
        .map_err(|e| anyhow::anyhow!("全局扩展脚本有错误：{e}"))?;
    let main = ctx
        .global_object()
        .get(js_string!("main"), &mut ctx)
        .map_err(js)?;
    let Some(f) = main.as_callable() else {
        bail!("全局扩展脚本里没有 function main(config, profileName)");
    };
    let arg = JsValue::from_json(&json, &mut ctx).map_err(js)?;
    let name = JsValue::from(js_string!(profile_name));
    let out = f
        .call(&JsValue::undefined(), &[arg, name], &mut ctx)
        .map_err(|e| anyhow::anyhow!("全局扩展脚本运行出错：{e}"))?;
    if out.is_undefined() || out.is_null() {
        bail!("全局扩展脚本的 main 没有返回 config（是否漏了 return config;？）");
    }
    let json = out
        .to_json(&mut ctx)
        .map_err(|e| anyhow::anyhow!("全局扩展脚本返回值无法转换：{e}"))?;
    match serde_json::from_value::<Value>(json).context("全局扩展脚本返回值无法转换")?
    {
        Value::Mapping(m) => Ok(m),
        _ => bail!("全局扩展脚本必须返回一个对象（config）"),
    }
}

/// Steps 1–3 on a subscription's text; returns YAML for `profile::build`.
pub fn enhance(
    profile: &str,
    edits: &RuleEdits,
    ext: &Extension,
    profile_name: &str,
) -> anyhow::Result<String> {
    let mut m = crate::profile::parse_profile(profile)?;
    apply_rule_edits(&mut m, edits);
    apply_merge(&mut m, &ext.merge)?;
    let m = run_script(m, &ext.script, profile_name)?;
    serde_yaml::to_string(&Value::Mapping(m)).context("生成配置失败")
}

#[cfg(test)]
mod tests {
    use super::*;

    const P: &str = "proxies:\n  - {name: a, type: ss, server: x, port: 1, cipher: aes-128-gcm, password: p}\nproxy-groups:\n  - {name: G, type: select, proxies: [a, DIRECT]}\nrules:\n  - DOMAIN,x.com,G\n  - DOMAIN,y.com,DIRECT\n  - MATCH,G\n";

    fn rules(t: &str) -> Vec<String> {
        crate::profile::parse_profile(t).unwrap()["rules"]
            .as_sequence()
            .unwrap()
            .iter()
            .map(|r| r.as_str().unwrap().to_string())
            .collect()
    }

    #[test]
    fn rule_edits_keep_match_last() {
        let e = RuleEdits {
            prepend: vec!["DOMAIN,first.com,DIRECT".into()],
            append: vec!["DOMAIN,late.com,G".into()],
            delete: vec!["DOMAIN,y.com,DIRECT".into()],
        };
        let out = enhance(P, &e, &Extension::default(), "p").unwrap();
        assert_eq!(
            rules(&out),
            [
                "DOMAIN,first.com,DIRECT",
                "DOMAIN,x.com,G",
                "DOMAIN,late.com,G",
                "MATCH,G"
            ]
        );
    }

    #[test]
    fn merge_inserts_and_overrides() {
        let ext = Extension {
            merge: "prepend-rules: [\"DOMAIN,m.com,DIRECT\"]\nappend-proxy-groups:\n  - {name: H, type: select, proxies: [DIRECT]}\nprofile: {store-selected: false}\nunified-delay: true\n".into(),
            script: String::new(),
        };
        let out = enhance(P, &RuleEdits::default(), &ext, "p").unwrap();
        let m = crate::profile::parse_profile(&out).unwrap();
        assert_eq!(rules(&out)[0], "DOMAIN,m.com,DIRECT");
        assert_eq!(m["proxy-groups"].as_sequence().unwrap().len(), 2);
        assert_eq!(m["unified-delay"].as_bool(), Some(true));
        assert!(m.get("prepend-rules").is_none());
    }

    #[test]
    fn script_changes_config() {
        let ext = Extension {
            merge: String::new(),
            script: "function main(config, name) {\n  config.rules.unshift('DOMAIN,' + name + '.com,DIRECT');\n  config['log-level'] = 'warning';\n  console.log('ok');\n  return config;\n}".into(),
        };
        let out = enhance(P, &RuleEdits::default(), &ext, "sub").unwrap();
        assert_eq!(rules(&out)[0], "DOMAIN,sub.com,DIRECT");
        assert!(out.contains("log-level: warning"));
    }

    #[test]
    fn script_errors_are_reported() {
        let bad = |s: &str| {
            let ext = Extension {
                merge: String::new(),
                script: s.into(),
            };
            enhance(P, &RuleEdits::default(), &ext, "p")
                .unwrap_err()
                .to_string()
        };
        assert!(bad("function main(c) { return c; ").contains("脚本有错误"));
        assert!(bad("var x = 1;").contains("没有 function main"));
        assert!(bad("function main(c) { c.rules.push(1); }").contains("没有返回"));
        assert!(bad("function main(c) { while (true) {} }").contains("运行出错"));
        // The untouched template is a no-op.
        let ext = Extension {
            merge: MERGE_TEMPLATE.into(),
            script: SCRIPT_TEMPLATE.into(),
        };
        assert_eq!(
            rules(&enhance(P, &RuleEdits::default(), &ext, "p").unwrap()),
            rules(P)
        );
    }
}
