//! Token and ACL helpers.
//!
//! Permissions involved:
//! - `current_user_sid` / `is_elevated`: none (queries the caller's own token).
//! - `create_private_dir`: write access to the parent directory and
//!   `WRITE_DAC` on the target; in practice requires administrator rights for
//!   `%ProgramData%\VeNet`.

use std::path::Path;

use windows::Win32::Foundation::{CloseHandle, HANDLE, HLOCAL, LocalFree};
use windows::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
    SE_FILE_OBJECT, SetNamedSecurityInfoW,
};
use windows::Win32::Security::{
    ACL, DACL_SECURITY_INFORMATION, GetSecurityDescriptorDacl, GetTokenInformation,
    PROTECTED_DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, TOKEN_ELEVATION,
    TOKEN_INFORMATION_CLASS, TOKEN_QUERY, TOKEN_USER, TokenElevation, TokenUser,
};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::core::{BOOL, HSTRING, PCWSTR, PWSTR};

struct OwnedHandle(HANDLE);
impl Drop for OwnedHandle {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

/// A security descriptor allocated by `ConvertStringSecurityDescriptorToSecurityDescriptorW`.
pub struct SecurityDescriptor(PSECURITY_DESCRIPTOR);

impl SecurityDescriptor {
    pub fn from_sddl(sddl: &str) -> windows::core::Result<Self> {
        let mut sd = PSECURITY_DESCRIPTOR::default();
        unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                &HSTRING::from(sddl),
                SDDL_REVISION_1,
                &mut sd,
                None,
            )?;
        }
        Ok(Self(sd))
    }

    pub fn as_raw(&self) -> PSECURITY_DESCRIPTOR {
        self.0
    }

    fn dacl(&self) -> windows::core::Result<*mut ACL> {
        let mut present = BOOL(0);
        let mut defaulted = BOOL(0);
        let mut dacl: *mut ACL = std::ptr::null_mut();
        unsafe { GetSecurityDescriptorDacl(self.0, &mut present, &mut dacl, &mut defaulted)? };
        Ok(dacl)
    }
}

impl Drop for SecurityDescriptor {
    fn drop(&mut self) {
        unsafe {
            let _ = LocalFree(Some(HLOCAL(self.0.0)));
        }
    }
}

fn token_information<T>(class: TOKEN_INFORMATION_CLASS) -> windows::core::Result<Vec<u64>> {
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token)?;
        let token = OwnedHandle(token);
        let mut len = 0u32;
        // First call only reports the needed size (fails with ERROR_INSUFFICIENT_BUFFER).
        let _ = GetTokenInformation(token.0, class, None, 0, &mut len);
        let bytes = (len as usize).max(std::mem::size_of::<T>());
        // u64 storage keeps the returned structure correctly aligned.
        let mut buf = vec![0u64; bytes.div_ceil(8)];
        // Pass the exact size: fixed-size classes such as TokenElevation fail
        // with ERROR_BAD_LENGTH when the length is larger than the structure.
        GetTokenInformation(
            token.0,
            class,
            Some(buf.as_mut_ptr().cast()),
            bytes as u32,
            &mut len,
        )?;
        Ok(buf)
    }
}

/// String SID (`S-1-5-21-...`) of the user that owns the current process token.
pub fn current_user_sid() -> windows::core::Result<String> {
    let buf = token_information::<TOKEN_USER>(TokenUser)?;
    unsafe {
        let user = &*(buf.as_ptr() as *const TOKEN_USER);
        let mut s = PWSTR::null();
        ConvertSidToStringSidW(user.User.Sid, &mut s)?;
        let out = s.to_string().unwrap_or_default();
        let _ = LocalFree(Some(HLOCAL(s.0.cast())));
        Ok(out)
    }
}

/// Whether the current process runs with an elevated (administrator) token.
pub fn is_elevated() -> bool {
    token_information::<TOKEN_ELEVATION>(TokenElevation)
        .map(|buf| unsafe { (*(buf.as_ptr() as *const TOKEN_ELEVATION)).TokenIsElevated != 0 })
        .unwrap_or(false)
}

/// Accepts only well-formed string SIDs, so a SID can be embedded in SDDL safely.
pub fn is_valid_sid_string(sid: &str) -> bool {
    let parts: Vec<&str> = sid.split('-').collect();
    parts.len() >= 3
        && parts[0] == "S"
        && parts[1] == "1"
        && parts[2..]
            .iter()
            .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
}

/// Creates `dir` (and parents) and replaces its DACL with a protected one:
/// SYSTEM and Administrators get full control, `reader_sid` gets read access.
/// Children inherit it, so files written later get the same protection.
pub fn create_private_dir(dir: &Path, reader_sid: &str) -> Result<(), String> {
    if !is_valid_sid_string(reader_sid) {
        return Err(format!("无效的用户 SID：{reader_sid}"));
    }
    std::fs::create_dir_all(dir).map_err(|e| format!("创建目录 {} 失败：{e}", dir.display()))?;
    let sddl = format!("D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;FRFX;;;{reader_sid})");
    let sd =
        SecurityDescriptor::from_sddl(&sddl).map_err(|e| format!("构造安全描述符失败：{e}"))?;
    let dacl = sd.dacl().map_err(|e| format!("读取 DACL 失败：{e}"))?;
    let path = HSTRING::from(dir.as_os_str());
    let err = unsafe {
        SetNamedSecurityInfoW(
            PCWSTR(path.as_ptr()),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
            None,
            None,
            Some(dacl as *const ACL),
            None,
        )
    };
    if err.is_err() {
        return Err(format!(
            "设置目录 {} 的权限失败：{}",
            dir.display(),
            windows::core::Error::from(err.to_hresult())
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sid_validation() {
        assert!(is_valid_sid_string("S-1-5-18"));
        assert!(is_valid_sid_string(
            "S-1-5-21-1004336348-1177238915-682003330-512"
        ));
        assert!(!is_valid_sid_string("S-1-5-18)(A;;FA;;;WD"));
        assert!(!is_valid_sid_string("S-1"));
        assert!(!is_valid_sid_string("S-1-5--1"));
        assert!(!is_valid_sid_string("X-1-5-18"));
    }

    #[test]
    fn elevation_query_succeeds() {
        // is_elevated() reports "not elevated" on any query error, so the
        // query itself must work (the test runs unelevated or elevated alike).
        token_information::<TOKEN_ELEVATION>(TokenElevation).unwrap();
    }

    #[test]
    fn own_sid_is_valid() {
        let sid = current_user_sid().unwrap();
        assert!(is_valid_sid_string(&sid), "{sid}");
    }
}
