//! The Clash (mihomo) link script, and its injection into Clash Verge Rev.
//!
//! The script keeps Clash's own rule splitting and hands everything that would
//! leave DIRECT to VeNet:
//! - every `DIRECT` in rules, sub-rules and proxy groups becomes the `VeNet`
//!   select group (DIRECT by default; VeNet flips it to `VeNet-Auto` when the
//!   takeover switch is on);
//! - `VeNet-Auto` is a fallback group (VeNet-Core → DIRECT), so Clash falls
//!   back to DIRECT by itself if VeNet is not running;
//! - `PROCESS-NAME,venet-core.exe,DIRECT` keeps VeNet's own traffic out of the loop.
//!
//! Clash Verge Rev mode injects a marked block at the end of the user's global
//! extension script (`profiles/Script.js`). The block wraps the user's `main`
//! (reassignment runs after hoisting, so the original keeps working) and is
//! removed byte-exactly when the mode changes or the service is deleted.
//! Permissions: write access to the user's profile folder (the user, SYSTEM, admins).

use std::path::{Path, PathBuf};

use anyhow::{Context as _, bail};
use serde::Serialize;

pub const CORE_PROXY: &str = "VeNet-Core";
pub const HEALTH_URL: &str = "http://connectivitycheck.platform.hicloud.com/generate_204";
const BEGIN: &str = "// >>> VeNet BEGIN";
const END: &str = "// <<< VeNet END";
const VERGE_DIR: &str = r"AppData\Roaming\io.github.clash-verge-rev.clash-verge-rev";
const DEFAULT_MAIN: &str = "function main(config, profileName) {\n  return config;\n}\n";

pub struct ScriptParams<'a> {
    pub port: u16,
    pub group: &'a str,
    pub target: &'a str,
    pub dialer_proxy: bool,
}

fn js(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_else(|_| "\"\"".into())
}

/// `function venetLink(config) { ... }` — the transformation itself.
fn link_function(p: &ScriptParams) -> String {
    format!(
        r#"function venetLink(config) {{
  const PORT = {port};
  const GROUP = {group};
  const TARGET = {target};
  const CORE = {core};
  const DIALER_PROXY = {dialer};
  const OPTS = ["no-resolve", "src"];

  config.proxies = (config.proxies || []).filter((p) => p.name !== CORE);
  let groups = (config["proxy-groups"] || []).filter((g) => g.name !== GROUP && g.name !== TARGET);
  if (DIALER_PROXY) {{
    for (const p of config.proxies) {{
      if (!p["dialer-proxy"]) p["dialer-proxy"] = GROUP;
    }}
  }}
  groups = groups.map((g) => ({{ ...g, proxies: (g.proxies || []).map((n) => (n === "DIRECT" ? GROUP : n)) }}));
  config.proxies.push({{ name: CORE, type: "socks5", server: "127.0.0.1", port: PORT, udp: true }});
  groups.push(
    {{ name: TARGET, type: "fallback", proxies: [CORE, "DIRECT"], url: {health}, interval: 10, timeout: 3000, lazy: false }},
    {{ name: GROUP, type: "select", proxies: ["DIRECT", TARGET] }},
  );
  config["proxy-groups"] = groups;

  const retarget = (rule) => {{
    if (typeof rule !== "string") return rule;
    const parts = rule.split(",");
    let i = parts.length - 1;
    while (i > 0 && OPTS.includes(parts[i].trim())) i--;
    if (parts[i].trim() === "DIRECT") parts[i] = GROUP;
    return parts.join(",");
  }};
  const self = "PROCESS-NAME,venet-core.exe,DIRECT";
  config.rules = [self, ...(config.rules || []).filter((r) => r !== self).map(retarget)];
  if (config["sub-rules"]) {{
    for (const k of Object.keys(config["sub-rules"])) config["sub-rules"][k] = config["sub-rules"][k].map(retarget);
  }}
  return config;
}}"#,
        port = p.port,
        group = js(p.group),
        target = js(p.target),
        core = js(CORE_PROXY),
        dialer = p.dialer_proxy,
        health = js(HEALTH_URL),
    )
}

/// Stand-alone extension script (pasted by the user, e.g. for Clash Mi).
pub fn standalone(p: &ScriptParams) -> String {
    format!(
        "// VeNet 联动脚本（端口 {port}）。作为 mihomo 客户端的扩展脚本 / 覆写脚本使用。\n\
         // 规则和策略组中所有 DIRECT 改为 {group}；{group} 由 VeNet 在接管时切到 {target}，\n\
         // {target} 在 VeNet 未运行时自动回落 DIRECT。\n\
         function main(config, profileName) {{\n  return venetLink(config);\n}}\n\n{link}\n",
        port = p.port,
        group = p.group,
        target = p.target,
        link = link_function(p)
    )
}

/// Block appended to Clash Verge's global script.
fn injection_block(p: &ScriptParams) -> String {
    let link = link_function(p).replace('\n', "\n  ");
    format!(
        "{BEGIN}（由 VeNet 自动写入，端口 {port}；在 VeNet 切换模式或删除服务时自动移除，请勿手动修改）\n\
         main = (function (userMain) {{\n  {link}\n  return function (config, profileName) {{\n    \
         const out = typeof userMain === \"function\" ? userMain(config, profileName) : config;\n    \
         return venetLink(out || config);\n  }};\n}})(typeof main === \"function\" ? main : undefined);\n{END}\n",
        port = p.port,
    )
}

/// Removes VeNet's block (and the newline that separated it) from `text`.
fn strip_block(text: &str) -> String {
    let Some(start) = text.find(BEGIN) else {
        return text.to_string();
    };
    let Some(end_rel) = text[start..].find(END) else {
        return text.to_string();
    };
    let mut end = start + end_rel + END.len();
    if text[end..].starts_with("\r\n") {
        end += 2;
    } else if text[end..].starts_with('\n') {
        end += 1;
    }
    let mut head = text[..start].to_string();
    // The newline we added before the block.
    if head.ends_with("\n\n") {
        head.pop();
    }
    head + &text[end..]
}

/// Profile folder of the user whose settings VeNet manages.
fn user_profile() -> anyhow::Result<PathBuf> {
    let (_, sid) = crate::sysproxy::target_user()?;
    if sid.is_empty() {
        return std::env::var_os("USERPROFILE")
            .map(PathBuf::from)
            .context("找不到当前用户目录");
    }
    crate::sysproxy::profile_dir(&sid)
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct VergeState {
    /// Clash Verge Rev data folder exists for the user.
    pub installed: bool,
    pub script_path: Option<String>,
    /// VeNet's block is present and up to date.
    pub injected: bool,
    pub error: Option<String>,
}

pub fn verge_script_path() -> anyhow::Result<PathBuf> {
    let dir = user_profile()?.join(VERGE_DIR);
    if !dir.is_dir() {
        bail!("没有找到 Clash Verge Rev 的配置目录（{}）", dir.display());
    }
    Ok(dir.join("profiles").join("Script.js"))
}

fn read_or_default(path: &Path) -> anyhow::Result<String> {
    match std::fs::read_to_string(path) {
        Ok(t) => Ok(t),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(DEFAULT_MAIN.to_string()),
        Err(e) => Err(e).with_context(|| format!("读取 {} 失败", path.display())),
    }
}

fn write_atomic(path: &Path, text: &str) -> anyhow::Result<()> {
    let tmp = path.with_extension("js.venet-tmp");
    std::fs::write(&tmp, text).with_context(|| format!("写入 {} 失败", tmp.display()))?;
    std::fs::rename(&tmp, path).with_context(|| format!("写入 {} 失败", path.display()))
}

/// Ensures the current block is in Clash Verge's global script.
/// Returns (state, changed) — `changed` means Clash Verge must reload its config.
pub fn verge_inject(p: &ScriptParams) -> (VergeState, bool, Option<PathBuf>) {
    let mut st = VergeState::default();
    let path = match verge_script_path() {
        Ok(p) => p,
        Err(e) => {
            st.error = Some(format!("{e:#}"));
            return (st, false, None);
        }
    };
    st.installed = true;
    st.script_path = Some(path.display().to_string());
    let result = (|| -> anyhow::Result<bool> {
        let current = read_or_default(&path)?;
        let base = strip_block(&current);
        if base.contains("const main") || base.contains("let main") {
            bail!(
                "Clash Verge 全局扩展脚本里的 main 不是用 function 定义的，无法自动注入。请改为 function main(config, profileName) {{ ... }}"
            );
        }
        let base = if base.contains("function main") {
            base
        } else {
            format!("{DEFAULT_MAIN}{base}")
        };
        let mut wanted = base.clone();
        if !wanted.ends_with('\n') {
            wanted.push('\n');
        }
        wanted.push('\n');
        wanted.push_str(&injection_block(p));
        if wanted == current {
            return Ok(false);
        }
        let backup = path.with_extension("js.venet-backup");
        if !backup.exists() && path.exists() {
            std::fs::copy(&path, &backup)
                .with_context(|| format!("备份 {} 失败", path.display()))?;
        }
        write_atomic(&path, &wanted)?;
        tracing::info!(
            "已向 Clash Verge 全局扩展脚本注入 VeNet 联动：{}",
            path.display()
        );
        Ok(true)
    })();
    match result {
        Ok(changed) => {
            st.injected = true;
            (st, changed, Some(path))
        }
        Err(e) => {
            st.error = Some(format!("{e:#}"));
            (st, false, None)
        }
    }
}

/// Removes VeNet's block from a script file. Missing file / block is fine.
pub fn verge_remove(path: &Path) -> anyhow::Result<bool> {
    let current = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e).with_context(|| format!("读取 {} 失败", path.display())),
    };
    let stripped = strip_block(&current);
    if stripped == current {
        return Ok(false);
    }
    write_atomic(path, &stripped)?;
    tracing::info!(
        "已从 Clash Verge 全局扩展脚本移除 VeNet 联动：{}",
        path.display()
    );
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn params() -> ScriptParams<'static> {
        ScriptParams {
            port: 10823,
            group: "VeNet",
            target: "VeNet-Auto",
            dialer_proxy: false,
        }
    }

    #[test]
    fn inject_and_strip_roundtrip() {
        let user = "// user script\nfunction main(config, profileName) {\n  config.x = 1;\n  return config;\n}\n";
        let injected = format!("{user}\n{}", injection_block(&params()));
        assert!(injected.contains(BEGIN) && injected.contains(END));
        assert_eq!(strip_block(&injected), user);
        assert_eq!(strip_block(user), user);
    }

    #[test]
    fn standalone_mentions_port() {
        let s = standalone(&params());
        assert!(s.contains("const PORT = 10823;"));
        assert!(s.contains("function main(config, profileName)"));
    }
}
