//! Windows system proxy (WinINet "Internet Settings") for the logged-in user.
//!
//! The service runs as SYSTEM, so it edits the user's hive under
//! `HKEY_USERS\<SID>` (the user of the active console session). In console
//! mode it edits `HKEY_CURRENT_USER`. Chromium-based browsers watch this key
//! and pick changes up immediately; the GUI additionally broadcasts
//! `INTERNET_OPTION_SETTINGS_CHANGED` in the user's session.
//!
//! Before the first change every relevant value is saved byte-for-byte; the
//! restore writes those exact bytes back (or deletes values that did not
//! exist). The restore only happens while the settings are still the ones
//! VeNet wrote, so a change made by someone else in between is never undone.
//!
//! Permissions: SYSTEM or an administrator for `HKEY_USERS\<SID>`; none for HKCU.

use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::{
    CloseHandle, ERROR_FILE_NOT_FOUND, HANDLE, HLOCAL, LocalFree, NO_ERROR, WIN32_ERROR,
};
use windows::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows::Win32::Security::{GetTokenInformation, TOKEN_USER, TokenUser};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_USERS, KEY_READ, KEY_WRITE, REG_BINARY, REG_DWORD, REG_SZ,
    REG_VALUE_TYPE, RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
};
use windows::Win32::System::RemoteDesktop::{WTSGetActiveConsoleSessionId, WTSQueryUserToken};
use windows::core::{HSTRING, PWSTR};

const SETTINGS: &str = r"Software\Microsoft\Windows\CurrentVersion\Internet Settings";
const CONNECTIONS: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Internet Settings\Connections";
const BLOB: &str = "DefaultConnectionSettings";
const VALUES: &[&str] = &[
    "ProxyEnable",
    "ProxyServer",
    "ProxyOverride",
    "AutoConfigURL",
];

/// Addresses that must not go through the proxy.
pub const BYPASS: &str = "localhost;127.*;10.*;172.16.*;172.17.*;172.18.*;172.19.*;172.20.*;172.21.*;172.22.*;172.23.*;172.24.*;172.25.*;172.26.*;172.27.*;172.28.*;172.29.*;172.30.*;172.31.*;192.168.*;169.254.*;<local>";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SavedValue {
    pub key: String,
    pub name: String,
    /// `None` = the value did not exist.
    pub kind: Option<u32>,
    pub data: Vec<u8>,
}

/// Original settings, persisted in config.json until restored.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SysProxyBackup {
    /// User whose settings were changed (empty = HKCU of the console run).
    pub sid: String,
    pub values: Vec<SavedValue>,
    /// `ProxyServer` value VeNet wrote.
    pub applied_server: String,
}

struct Key(HKEY);
impl Drop for Key {
    fn drop(&mut self) {
        unsafe {
            let _ = RegCloseKey(self.0);
        }
    }
}

fn check(e: WIN32_ERROR, what: &str) -> anyhow::Result<()> {
    if e == NO_ERROR {
        Ok(())
    } else {
        Err(anyhow::anyhow!(
            "{what}：{}",
            windows::core::Error::from(e.to_hresult())
        ))
    }
}

/// Root key and SID of the user whose proxy settings are managed.
pub fn target_user() -> anyhow::Result<(HKEY, String)> {
    if !venet_common::security::is_elevated() || !is_system() {
        return Ok((HKEY_CURRENT_USER, String::new()));
    }
    // Service: the user logged in at the console.
    let sid = unsafe {
        let session = WTSGetActiveConsoleSessionId();
        if session == u32::MAX {
            anyhow::bail!("当前没有已登录的用户，无法设置系统代理");
        }
        let mut token = HANDLE::default();
        WTSQueryUserToken(session, &mut token)
            .map_err(|e| anyhow::anyhow!("获取登录用户失败：{e}"))?;
        let sid = token_sid(token);
        let _ = CloseHandle(token);
        sid?
    };
    Ok((HKEY_USERS, sid))
}

fn is_system() -> bool {
    venet_common::security::current_user_sid()
        .map(|s| s == "S-1-5-18")
        .unwrap_or(false)
}

fn token_sid(token: HANDLE) -> anyhow::Result<String> {
    unsafe {
        let mut len = 0u32;
        let _ = GetTokenInformation(token, TokenUser, None, 0, &mut len);
        let mut buf = vec![0u64; (len as usize).div_ceil(8).max(8)];
        GetTokenInformation(
            token,
            TokenUser,
            Some(buf.as_mut_ptr().cast()),
            (buf.len() * 8) as u32,
            &mut len,
        )?;
        let user = &*(buf.as_ptr() as *const TOKEN_USER);
        let mut s = PWSTR::null();
        ConvertSidToStringSidW(user.User.Sid, &mut s)?;
        let out = s.to_string().unwrap_or_default();
        let _ = LocalFree(Some(HLOCAL(s.0.cast())));
        Ok(out)
    }
}

fn open(root: HKEY, sid: &str, path: &str, write: bool) -> anyhow::Result<Key> {
    let full = if sid.is_empty() {
        path.to_string()
    } else {
        format!(r"{sid}\{path}")
    };
    let mut h = HKEY::default();
    let access = if write {
        KEY_READ | KEY_WRITE
    } else {
        KEY_READ
    };
    check(
        unsafe { RegOpenKeyExW(root, &HSTRING::from(full.as_str()), None, access, &mut h) },
        "打开代理设置注册表项失败",
    )?;
    Ok(Key(h))
}

fn read_value(k: &Key, name: &str) -> anyhow::Result<(Option<u32>, Vec<u8>)> {
    let name_h = HSTRING::from(name);
    let mut kind = REG_VALUE_TYPE::default();
    let mut len = 0u32;
    let e = unsafe { RegQueryValueExW(k.0, &name_h, None, Some(&mut kind), None, Some(&mut len)) };
    if e == ERROR_FILE_NOT_FOUND {
        return Ok((None, Vec::new()));
    }
    check(e, "读取代理设置失败")?;
    let mut data = vec![0u8; len as usize];
    check(
        unsafe {
            RegQueryValueExW(
                k.0,
                &name_h,
                None,
                Some(&mut kind),
                Some(data.as_mut_ptr()),
                Some(&mut len),
            )
        },
        "读取代理设置失败",
    )?;
    data.truncate(len as usize);
    Ok((Some(kind.0), data))
}

fn write_value(k: &Key, name: &str, kind: REG_VALUE_TYPE, data: &[u8]) -> anyhow::Result<()> {
    check(
        unsafe { RegSetValueExW(k.0, &HSTRING::from(name), None, kind, Some(data)) },
        "写入代理设置失败",
    )
}

fn delete_value(k: &Key, name: &str) -> anyhow::Result<()> {
    let e = unsafe { RegDeleteValueW(k.0, &HSTRING::from(name)) };
    if e == ERROR_FILE_NOT_FOUND {
        Ok(())
    } else {
        check(e, "删除代理设置失败")
    }
}

fn wide_sz(s: &str) -> Vec<u8> {
    s.encode_utf16()
        .chain(std::iter::once(0))
        .flat_map(|c| c.to_le_bytes())
        .collect()
}

fn from_wide_sz(b: &[u8]) -> String {
    let w: Vec<u16> = b
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| u16::from_le_bytes(*c))
        .take_while(|&c| c != 0)
        .collect();
    String::from_utf16_lossy(&w)
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

/// Builds a `DefaultConnectionSettings` blob for "manual proxy, no PAC, no
/// auto-detect", keeping the version and any trailing bytes of the old blob.
pub fn build_blob(old: &[u8], server: &str, bypass: &str) -> Vec<u8> {
    let (version, counter, tail) = (|| {
        let version = u32_at(old, 0)?;
        let counter = u32_at(old, 4)?;
        let mut at = 12;
        for _ in 0..3 {
            let len = u32_at(old, at)? as usize;
            at += 4 + len;
        }
        Some((version, counter, old.get(at..)?.to_vec()))
    })()
    .unwrap_or((0x46, 0, vec![0u8; 32]));
    let mut b = Vec::new();
    b.extend_from_slice(&version.to_le_bytes());
    b.extend_from_slice(&counter.wrapping_add(1).to_le_bytes());
    b.extend_from_slice(&0x03u32.to_le_bytes()); // PROXY_TYPE_DIRECT | PROXY_TYPE_PROXY
    for s in [server, bypass, ""] {
        b.extend_from_slice(&(s.len() as u32).to_le_bytes());
        b.extend_from_slice(s.as_bytes());
    }
    b.extend_from_slice(&tail);
    b
}

fn snapshot(root: HKEY, sid: &str) -> anyhow::Result<Vec<SavedValue>> {
    let settings = open(root, sid, SETTINGS, false)?;
    let mut out = Vec::new();
    for name in VALUES {
        let (kind, data) = read_value(&settings, name)?;
        out.push(SavedValue {
            key: SETTINGS.into(),
            name: (*name).into(),
            kind,
            data,
        });
    }
    let (kind, data) = match open(root, sid, CONNECTIONS, false) {
        Ok(k) => read_value(&k, BLOB)?,
        Err(_) => (None, Vec::new()),
    };
    out.push(SavedValue {
        key: CONNECTIONS.into(),
        name: BLOB.into(),
        kind,
        data,
    });
    Ok(out)
}

/// Profile folder of a user (`HKLM\...\ProfileList\<SID>\ProfileImagePath`).
pub fn profile_dir(sid: &str) -> anyhow::Result<std::path::PathBuf> {
    use windows::Win32::System::Registry::HKEY_LOCAL_MACHINE;
    let path = format!(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\ProfileList\{sid}");
    let k = open(HKEY_LOCAL_MACHINE, "", &path, false)?;
    let (_, data) = read_value(&k, "ProfileImagePath")?;
    let mut dir = from_wide_sz(&data);
    if let Some(rest) = dir.strip_prefix("%SystemDrive%") {
        dir = format!(
            "{}{rest}",
            std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into())
        );
    }
    if dir.is_empty() {
        anyhow::bail!("找不到用户 {sid} 的个人文件夹");
    }
    Ok(std::path::PathBuf::from(dir))
}

/// The user's current system proxy if it is enabled and not VeNet's
/// (`ours` = VeNet's server string), for the pre-enable conflict check.
pub fn other_proxy(ours: &str) -> anyhow::Result<Option<String>> {
    let (root, sid) = target_user()?;
    let settings = open(root, &sid, SETTINGS, false)?;
    let (_, enable) = read_value(&settings, "ProxyEnable")?;
    let (_, server) = read_value(&settings, "ProxyServer")?;
    let (_, pac) = read_value(&settings, "AutoConfigURL")?;
    let server = from_wide_sz(&server);
    let pac = from_wide_sz(&pac);
    if !pac.is_empty() {
        return Ok(Some(format!("自动配置脚本 {pac}")));
    }
    Ok((u32_at(&enable, 0) == Some(1) && !server.is_empty() && server != ours).then_some(server))
}

/// Whether the user's settings are still exactly the proxy VeNet set.
pub fn is_ours(backup: &SysProxyBackup) -> anyhow::Result<bool> {
    let root = if backup.sid.is_empty() {
        HKEY_CURRENT_USER
    } else {
        HKEY_USERS
    };
    let settings = open(root, &backup.sid, SETTINGS, false)?;
    let (_, enable) = read_value(&settings, "ProxyEnable")?;
    let (_, server) = read_value(&settings, "ProxyServer")?;
    Ok(u32_at(&enable, 0) == Some(1) && from_wide_sz(&server) == backup.applied_server)
}

/// What the user's system proxy points at now (`None` when disabled).
pub fn current_server(backup: &SysProxyBackup) -> anyhow::Result<Option<String>> {
    let root = if backup.sid.is_empty() {
        HKEY_CURRENT_USER
    } else {
        HKEY_USERS
    };
    let settings = open(root, &backup.sid, SETTINGS, false)?;
    let (_, enable) = read_value(&settings, "ProxyEnable")?;
    if u32_at(&enable, 0) != Some(1) {
        return Ok(None);
    }
    let (_, server) = read_value(&settings, "ProxyServer")?;
    Ok(Some(from_wide_sz(&server)).filter(|s| !s.is_empty()))
}

/// Points the user's system proxy at `server`. Returns the backup of the
/// previous settings (caller persists it before anything else).
pub fn apply(server: &str) -> anyhow::Result<SysProxyBackup> {
    let (root, sid) = target_user()?;
    let values = snapshot(root, &sid)?;
    let backup = SysProxyBackup {
        sid: sid.clone(),
        values,
        applied_server: server.to_string(),
    };
    write_proxy(root, &sid, server, &backup)?;
    Ok(backup)
}

/// Re-writes VeNet's proxy for a user with an existing backup.
pub fn reapply(backup: &SysProxyBackup) -> anyhow::Result<()> {
    let root = if backup.sid.is_empty() {
        HKEY_CURRENT_USER
    } else {
        HKEY_USERS
    };
    write_proxy(root, &backup.sid, &backup.applied_server, backup)
}

fn write_proxy(root: HKEY, sid: &str, server: &str, backup: &SysProxyBackup) -> anyhow::Result<()> {
    let settings = open(root, sid, SETTINGS, true)?;
    write_value(&settings, "ProxyEnable", REG_DWORD, &1u32.to_le_bytes())?;
    write_value(&settings, "ProxyServer", REG_SZ, &wide_sz(server))?;
    write_value(&settings, "ProxyOverride", REG_SZ, &wide_sz(BYPASS))?;
    delete_value(&settings, "AutoConfigURL")?;
    let old_blob = backup
        .values
        .iter()
        .find(|v| v.name == BLOB)
        .map(|v| v.data.clone())
        .unwrap_or_default();
    if let Ok(conn) = open(root, sid, CONNECTIONS, true) {
        write_value(
            &conn,
            BLOB,
            REG_BINARY,
            &build_blob(&old_blob, server, BYPASS),
        )?;
    }
    Ok(())
}

/// Writes the saved bytes back exactly.
pub fn restore(backup: &SysProxyBackup) -> anyhow::Result<()> {
    let root = if backup.sid.is_empty() {
        HKEY_CURRENT_USER
    } else {
        HKEY_USERS
    };
    for v in &backup.values {
        let Ok(k) = open(root, &backup.sid, &v.key, true) else {
            continue;
        };
        match v.kind {
            Some(kind) => write_value(&k, &v.name, REG_VALUE_TYPE(kind), &v.data)?,
            None => delete_value(&k, &v.name)?,
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blob_keeps_version_and_tail() {
        let mut old = Vec::new();
        old.extend_from_slice(&0x46u32.to_le_bytes());
        old.extend_from_slice(&7u32.to_le_bytes());
        old.extend_from_slice(&0x09u32.to_le_bytes());
        for s in ["a:1", "", "http://pac"] {
            old.extend_from_slice(&(s.len() as u32).to_le_bytes());
            old.extend_from_slice(s.as_bytes());
        }
        old.extend_from_slice(&[9, 9, 9, 9]);
        let b = build_blob(&old, "127.0.0.1:10810", "<local>");
        assert_eq!(u32_at(&b, 0), Some(0x46));
        assert_eq!(u32_at(&b, 4), Some(8));
        assert_eq!(u32_at(&b, 8), Some(3));
        assert_eq!(u32_at(&b, 12), Some(15));
        assert_eq!(&b[16..31], b"127.0.0.1:10810");
        assert_eq!(&b[b.len() - 4..], &[9, 9, 9, 9]);
        // Garbage input falls back to a fresh blob.
        assert_eq!(u32_at(&build_blob(&[1, 2], "x", ""), 0), Some(0x46));
    }

    #[test]
    fn wide_roundtrip() {
        assert_eq!(from_wide_sz(&wide_sz("127.0.0.1:10810")), "127.0.0.1:10810");
    }

    /// Read-only: snapshot of the current user's settings succeeds.
    #[test]
    fn snapshot_current_user() {
        let v = snapshot(HKEY_CURRENT_USER, "").unwrap();
        assert_eq!(v.len(), VALUES.len() + 1);
    }
}
