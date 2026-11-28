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
//! extension script (`profiles/Script.js`) while the takeover is active. The
//! block wraps the user's `main` (reassignment runs after hoisting, so the
//! original keeps working). Before the first write the original file is saved
//! byte-exactly ([`VergeBackup`] in config.json, plus a `Script.js.venet-backup`
//! copy for the user). When the takeover is switched off, the mode changes, or
//! the service stops or is deleted, the original is written back; if the file
//! was edited in the meantime, only VeNet's block is removed so the edits survive.
//! Permissions: write access to the user's profile folder (the user, SYSTEM, admins).

use std::path::{Path, PathBuf};

use anyhow::{Context as _, bail};
use serde::{Deserialize, Serialize};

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

/// Clash Verge's global script as it was before VeNet wrote into it.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct VergeBackup {
    pub path: String,
    /// Original content; `None` when the file did not exist.
    pub original: Option<String>,
    /// Exactly what VeNet last wrote, to tell whether someone edited the file since.
    pub written: String,
}

/// What [`verge_restore`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RestoreOutcome {
    /// The original was written back byte-exactly (or the file deleted if there was none).
    Restored,
    /// The file was edited after VeNet wrote it: only VeNet's block was removed.
    Stripped,
    /// Nothing of VeNet's was left in the file.
    Untouched,
}

pub fn verge_script_path() -> anyhow::Result<PathBuf> {
    let dir = user_profile()?.join(VERGE_DIR);
    if !dir.is_dir() {
        bail!("没有找到 Clash Verge Rev 的配置目录（{}）", dir.display());
    }
    Ok(dir.join("profiles").join("Script.js"))
}

/// File content, or `None` when it does not exist.
fn read_opt(path: &Path) -> anyhow::Result<Option<String>> {
    match std::fs::read_to_string(path) {
        Ok(t) => Ok(Some(t)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).with_context(|| format!("读取 {} 失败", path.display())),
    }
}

fn write_atomic(path: &Path, text: &str) -> anyhow::Result<()> {
    let tmp = path.with_extension("js.venet-tmp");
    std::fs::write(&tmp, text).with_context(|| format!("写入 {} 失败", tmp.display()))?;
    std::fs::rename(&tmp, path).with_context(|| format!("写入 {} 失败", path.display()))
}

/// The original to keep for `path`, given the file's current content and the
/// backup from the last injection (if any).
fn original_for(path: &str, current: Option<&str>, backup: Option<&VergeBackup>) -> Option<String> {
    match backup {
        // Still exactly what VeNet wrote: the saved original stays valid.
        Some(b) if b.path == path && current == Some(b.written.as_str()) => b.original.clone(),
        // Edited since (or no backup yet): the current file without VeNet's
        // block is the user's version now.
        _ => current.map(strip_block),
    }
}

/// The script with VeNet's block appended to `original`.
fn injected_text(original: Option<&str>, p: &ScriptParams) -> anyhow::Result<String> {
    let base = original.unwrap_or(DEFAULT_MAIN);
    if base.contains("const main") || base.contains("let main") {
        bail!(
            "Clash Verge 全局扩展脚本里的 main 不是用 function 定义的，无法自动注入。请改为 function main(config, profileName) {{ ... }}"
        );
    }
    let mut wanted = if base.contains("function main") {
        base.to_string()
    } else {
        format!("{DEFAULT_MAIN}{base}")
    };
    if !wanted.ends_with('\n') {
        wanted.push('\n');
    }
    wanted.push('\n');
    wanted.push_str(&injection_block(p));
    Ok(wanted)
}

/// Ensures the current block is in Clash Verge's global script. `persist` gets
/// the backup *before* the file is written, so the original can always be
/// restored. Returns (state, changed): `changed` means Clash Verge must reload
/// its config.
pub fn verge_inject(
    p: &ScriptParams,
    backup: Option<&VergeBackup>,
    persist: impl FnOnce(&VergeBackup) -> anyhow::Result<()>,
) -> (VergeState, bool) {
    let mut st = VergeState::default();
    let path = match verge_script_path() {
        Ok(p) => p,
        Err(e) => {
            st.error = Some(format!("{e:#}"));
            return (st, false);
        }
    };
    st.installed = true;
    let path_str = path.display().to_string();
    st.script_path = Some(path_str.clone());
    let result = (|| -> anyhow::Result<bool> {
        let current = read_opt(&path)?;
        let original = original_for(&path_str, current.as_deref(), backup);
        let wanted = injected_text(original.as_deref(), p)?;
        let next = VergeBackup {
            path: path_str.clone(),
            original,
            written: wanted.clone(),
        };
        if backup != Some(&next) {
            persist(&next).context("保存 Clash Verge 原脚本的备份失败，未写入")?;
            let side = path.with_extension("js.venet-backup");
            if let Some(o) = &next.original
                && !side.exists()
            {
                // A copy the user can find next to the script. An existing one
                // is never overwritten (it may be the user's oldest original);
                // the backup in config.json is the one VeNet restores from.
                if let Err(e) = std::fs::write(&side, o) {
                    tracing::warn!("写入 {} 失败：{e}", side.display());
                }
            }
        }
        if current.as_deref() == Some(wanted.as_str()) {
            return Ok(false);
        }
        write_atomic(&path, &wanted)?;
        tracing::info!(
            "已向 Clash Verge 全局扩展脚本注入 VeNet 联动（原脚本已备份）：{}",
            path.display()
        );
        Ok(true)
    })();
    match result {
        Ok(changed) => {
            st.injected = true;
            (st, changed)
        }
        Err(e) => {
            st.error = Some(format!("{e:#}"));
            (st, false)
        }
    }
}

/// Puts Clash Verge's global script back the way it was before VeNet.
pub fn verge_restore(b: &VergeBackup) -> anyhow::Result<RestoreOutcome> {
    let path = Path::new(&b.path);
    let outcome = match read_opt(path)? {
        Some(c) if c == b.written => {
            match &b.original {
                Some(o) => write_atomic(path, o)?,
                None => std::fs::remove_file(path)
                    .with_context(|| format!("删除 {} 失败", path.display()))?,
            }
            RestoreOutcome::Restored
        }
        Some(c) => {
            let stripped = strip_block(&c);
            if stripped == c {
                RestoreOutcome::Untouched
            } else {
                write_atomic(path, &stripped)?;
                RestoreOutcome::Stripped
            }
        }
        None => RestoreOutcome::Untouched,
    };
    match outcome {
        RestoreOutcome::Restored => {
            tracing::info!("已还原 Clash Verge 全局扩展脚本：{}", path.display())
        }
        RestoreOutcome::Stripped => tracing::info!(
            "Clash Verge 全局扩展脚本在注入后被修改过，只移除了 VeNet 联动并保留修改：{}",
            path.display()
        ),
        RestoreOutcome::Untouched => {}
    }
    Ok(outcome)
}

/// Removes VeNet's block from a script file (for configs written before
/// backups existed). Missing file / block is fine.
pub fn verge_remove(path: &Path) -> anyhow::Result<bool> {
    let Some(current) = read_opt(path)? else {
        return Ok(false);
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

/// Gives Clash Verge its original script back and clears the backup from
/// `cfg` (the caller saves it). Returns a line for the user when something
/// was done. On failure the backup is kept so a later attempt can finish.
pub fn verge_release(cfg: &mut crate::config::CoreConfig) -> anyhow::Result<Option<String>> {
    let mut line = None;
    if let Some(b) = &cfg.verge_backup {
        line = match verge_restore(b)? {
            RestoreOutcome::Restored => Some("已还原 Clash Verge 全局扩展脚本".to_string()),
            RestoreOutcome::Stripped => {
                Some("Clash Verge 全局扩展脚本被修改过，已只移除 VeNet 联动并保留修改".to_string())
            }
            RestoreOutcome::Untouched => None,
        };
        cfg.verge_backup = None;
    }
    if let Some(path) = &cfg.verge_injected {
        if verge_remove(Path::new(path))? {
            line = Some("已从 Clash Verge 全局扩展脚本移除 VeNet 联动".to_string());
        }
        cfg.verge_injected = None;
    }
    Ok(line)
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

    /// Simulates one inject (what `verge_inject` does after locating the file).
    fn inject_at(path: &Path, backup: Option<&VergeBackup>) -> VergeBackup {
        let p = path.display().to_string();
        let current = read_opt(path).unwrap();
        let original = original_for(&p, current.as_deref(), backup);
        let written = injected_text(original.as_deref(), &params()).unwrap();
        write_atomic(path, &written).unwrap();
        VergeBackup {
            path: p,
            original,
            written,
        }
    }

    fn temp_script(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("venet-test-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("Script.js")
    }

    #[test]
    fn restore_is_byte_exact() {
        let path = temp_script("exact");
        // CRLF, no trailing newline, BOM-less unicode: must come back unchanged.
        let user = "// 用户脚本\r\nfunction main(config) {\r\n  return config;\r\n}";
        std::fs::write(&path, user).unwrap();
        let b = inject_at(&path, None);
        // Re-applying keeps the original (not the injected text) as the backup.
        let b2 = inject_at(&path, Some(&b));
        assert_eq!(b2.original.as_deref(), Some(user));
        assert_eq!(verge_restore(&b2).unwrap(), RestoreOutcome::Restored);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), user);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn restore_removes_file_that_did_not_exist() {
        let path = temp_script("absent");
        let _ = std::fs::remove_file(&path);
        let b = inject_at(&path, None);
        assert_eq!(b.original, None);
        assert_eq!(verge_restore(&b).unwrap(), RestoreOutcome::Restored);
        assert!(!path.exists());
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn edits_after_injection_survive() {
        let path = temp_script("edited");
        std::fs::write(&path, "function main(c) { return c; }\n").unwrap();
        let b = inject_at(&path, None);
        // The user edits the script while VeNet's block is in it.
        let edited = format!("// added later\n{}", b.written);
        std::fs::write(&path, &edited).unwrap();
        // Restore keeps the edit and drops only the block.
        assert_eq!(verge_restore(&b).unwrap(), RestoreOutcome::Stripped);
        let now = std::fs::read_to_string(&path).unwrap();
        assert!(now.starts_with("// added later\n") && !now.contains(BEGIN));
        // A new injection backs up the edited version.
        std::fs::write(&path, &edited).unwrap();
        let b2 = inject_at(&path, Some(&b));
        assert!(
            b2.original
                .as_deref()
                .unwrap()
                .starts_with("// added later\n")
        );
        assert!(!b2.original.as_deref().unwrap().contains(BEGIN));
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }
}
