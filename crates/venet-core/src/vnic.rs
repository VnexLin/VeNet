//! VeNet's own virtual network adapter, built on Wintun (wintun.dll by
//! WireGuard LLC, see third_party/wintun).
//!
//! Lifecycle (all done by the user in the app, like the service):
//! - **Install**: loads wintun.dll and creates the adapter `VeNet` with a fixed
//!   GUID (so Windows keeps one network profile for it). Creating the first
//!   Wintun adapter installs the Wintun driver. `vnic_installed` is saved in
//!   config.json.
//! - A Wintun adapter only exists while its creator holds the handle, so the
//!   core re-creates it on every start while `vnic_installed` is set, and it
//!   disappears when the core stops.
//! - **Delete**: closes the adapter, asks Wintun to remove its driver (Wintun
//!   keeps the driver while other programs, e.g. a Clash TUN, still use it)
//!   and clears the flag. Deleting the service does the same.
//!
//! The adapter has no address or routes yet; the TUN takeover (M4b) adds them.
//! Needs administrator / SYSTEM rights.
//!
//! wintun.dll is looked up next to venet-core.exe; debug builds also use
//! `third_party/wintun/amd64/wintun.dll` from the source tree.

use std::path::PathBuf;
use std::sync::Mutex;

use anyhow::Context as _;
use serde::Serialize;
use venet_common::errcode::{self, Coded};
use windows::Win32::Foundation::{FreeLibrary, GetLastError, HMODULE};
use windows::Win32::NetworkManagement::IpHelper::ConvertInterfaceLuidToIndex;
use windows::Win32::NetworkManagement::Ndis::NET_LUID_LH;
use windows::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};
use windows::core::{GUID, HSTRING, PCSTR, PCWSTR, s};

/// Adapter name shown in Windows.
pub const VNIC_NAME: &str = "VeNet";
const TUNNEL_TYPE: &str = "VeNet";
/// Fixed adapter GUID: keeps the same NLA network profile across re-creations.
const VNIC_GUID: GUID = GUID::from_u128(0x6f1d3c2a_8b4e_4c59_9a61_5e0b7d2f4a10);
const DLL_NAME: &str = "wintun.dll";

type Handle = *mut std::ffi::c_void;
type CreateFn = unsafe extern "system" fn(PCWSTR, PCWSTR, *const GUID) -> Handle;
type CloseFn = unsafe extern "system" fn(Handle);
type DeleteDriverFn = unsafe extern "system" fn() -> i32;
type GetLuidFn = unsafe extern "system" fn(Handle, *mut NET_LUID_LH);
type DriverVersionFn = unsafe extern "system" fn() -> u32;

/// The functions VeNet uses from wintun.dll.
struct Api {
    lib: HMODULE,
    create: CreateFn,
    close: CloseFn,
    delete_driver: DeleteDriverFn,
    get_luid: GetLuidFn,
    driver_version: DriverVersionFn,
}

// SAFETY: wintun's functions are thread-safe; the module handle is only freed on drop.
unsafe impl Send for Api {}
unsafe impl Sync for Api {}

impl Drop for Api {
    fn drop(&mut self) {
        unsafe {
            let _ = FreeLibrary(self.lib);
        }
    }
}

/// Where wintun.dll is looked for, in order.
pub fn dll_candidates() -> Vec<PathBuf> {
    let mut v = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        v.push(exe.with_file_name(DLL_NAME));
    }
    if cfg!(debug_assertions) {
        v.push(
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join(r"..\..\third_party\wintun\amd64")
                .join(DLL_NAME),
        );
    }
    v
}

fn find_dll() -> Option<PathBuf> {
    dll_candidates()
        .into_iter()
        .find(|p| p.is_file())
        .map(|p| std::path::absolute(&p).unwrap_or(p))
}

unsafe fn proc<T>(lib: HMODULE, name: PCSTR) -> anyhow::Result<T> {
    let f = unsafe { GetProcAddress(lib, name) }
        .with_context(|| format!("wintun.dll 缺少函数 {}", unsafe { name.display() }))?;
    // SAFETY: the caller names the matching signature from wintun.h.
    Ok(unsafe { std::mem::transmute_copy::<_, T>(&f) })
}

impl Api {
    fn load() -> anyhow::Result<Self> {
        let path = find_dll().ok_or_else(|| {
            Coded::new(
                errcode::A_VNIC_DLL,
                format!(
                    "找不到 wintun.dll（查找位置：{}）",
                    dll_candidates()
                        .iter()
                        .map(|p| p.display().to_string())
                        .collect::<Vec<_>>()
                        .join("；")
                ),
            )
        })?;
        let h = HSTRING::from(path.as_os_str());
        // Only the DLL's own folder and System32 are searched for its imports.
        let lib = unsafe {
            LoadLibraryExW(
                &h,
                None,
                LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32,
            )
        }
        .map_err(|e| {
            Coded::new(
                errcode::A_VNIC_DLL,
                format!("加载 {} 失败：{e}", path.display()),
            )
        })?;
        let api = unsafe {
            (|| -> anyhow::Result<Self> {
                Ok(Self {
                    lib,
                    create: proc(lib, s!("WintunCreateAdapter"))?,
                    close: proc(lib, s!("WintunCloseAdapter"))?,
                    delete_driver: proc(lib, s!("WintunDeleteDriver"))?,
                    get_luid: proc(lib, s!("WintunGetAdapterLUID"))?,
                    driver_version: proc(lib, s!("WintunGetRunningDriverVersion"))?,
                })
            })()
        };
        if api.is_err() {
            unsafe {
                let _ = FreeLibrary(lib);
            }
        }
        api.map_err(|e| Coded::new(errcode::A_VNIC_DLL, format!("{e:#}")).into())
    }

    /// Version of the loaded Wintun driver as `major.minor`, if one is running.
    fn driver_version(&self) -> Option<String> {
        let v = unsafe { (self.driver_version)() };
        (v != 0).then(|| format!("{}.{}", v >> 16, v & 0xffff))
    }
}

/// A created adapter; dropping it removes the adapter.
struct Adapter {
    api: std::sync::Arc<Api>,
    handle: Handle,
}

unsafe impl Send for Adapter {}

impl Adapter {
    fn if_index(&self) -> Option<u32> {
        let mut luid = NET_LUID_LH::default();
        unsafe { (self.api.get_luid)(self.handle, &mut luid) };
        let mut index = 0u32;
        unsafe { ConvertInterfaceLuidToIndex(&luid, &mut index) }
            .ok()
            .ok()
            .map(|_| index)
    }
}

impl Drop for Adapter {
    fn drop(&mut self) {
        unsafe { (self.api.close)(self.handle) };
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct VnicStatus {
    pub name: &'static str,
    /// `{XXXXXXXX-...}`, as adapters are listed by `GET /adapters`.
    pub guid: String,
    /// Installed by the user (config.json); the core re-creates it on start.
    pub installed: bool,
    /// The adapter exists right now (held by this core).
    pub present: bool,
    pub if_index: Option<u32>,
    pub dll_path: Option<String>,
    pub driver_version: Option<String>,
    /// The core can create adapters (administrator / SYSTEM).
    pub can_manage: bool,
    /// Last failure re-creating the adapter at start-up.
    pub error: Option<String>,
}

pub fn guid_string() -> String {
    format!("{{{VNIC_GUID:?}}}").to_uppercase()
}

#[derive(Default)]
struct Inner {
    api: Option<std::sync::Arc<Api>>,
    adapter: Option<Adapter>,
    error: Option<String>,
}

pub struct Vnic {
    elevated: bool,
    inner: Mutex<Inner>,
}

impl Vnic {
    pub fn new(elevated: bool) -> Self {
        Self {
            elevated,
            inner: Mutex::new(Inner::default()),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn api(inner: &mut Inner) -> anyhow::Result<std::sync::Arc<Api>> {
        if let Some(a) = &inner.api {
            return Ok(a.clone());
        }
        let a = std::sync::Arc::new(Api::load()?);
        inner.api = Some(a.clone());
        Ok(a)
    }

    pub fn status(&self, installed: bool) -> VnicStatus {
        let inner = self.lock();
        VnicStatus {
            name: VNIC_NAME,
            guid: guid_string(),
            installed,
            present: inner.adapter.is_some(),
            if_index: inner.adapter.as_ref().and_then(Adapter::if_index),
            dll_path: find_dll().map(|p| p.display().to_string()),
            driver_version: inner.api.as_ref().and_then(|a| a.driver_version()),
            can_manage: self.elevated,
            error: inner.error.clone(),
        }
    }

    /// Creates the adapter unless this core already holds it.
    pub fn ensure(&self) -> anyhow::Result<()> {
        if !self.elevated {
            return Err(Coded::new(
                errcode::A_NOT_ELEVATED,
                "当前内核没有管理员权限，无法创建虚拟网卡。请安装并使用 VeNet 服务",
            )
            .into());
        }
        let mut inner = self.lock();
        if inner.adapter.is_some() {
            return Ok(());
        }
        let result = (|| -> anyhow::Result<Adapter> {
            let api = Self::api(&mut inner)?;
            let name = HSTRING::from(VNIC_NAME);
            let ty = HSTRING::from(TUNNEL_TYPE);
            let handle =
                unsafe { (api.create)(PCWSTR(name.as_ptr()), PCWSTR(ty.as_ptr()), &VNIC_GUID) };
            if handle.is_null() {
                let e = unsafe { GetLastError() };
                return Err(Coded::new(
                    errcode::A_VNIC_CREATE,
                    format!(
                        "创建虚拟网卡失败：{}",
                        windows::core::Error::from(e.to_hresult())
                    ),
                )
                .into());
            }
            Ok(Adapter { api, handle })
        })();
        match result {
            Ok(adapter) => {
                tracing::info!(
                    if_index = ?adapter.if_index(),
                    driver = ?adapter.api.driver_version(),
                    "已创建虚拟网卡 {VNIC_NAME}"
                );
                inner.adapter = Some(adapter);
                inner.error = None;
                Ok(())
            }
            Err(e) => {
                inner.error = Some(format!("{e:#}"));
                Err(e)
            }
        }
    }

    /// Removes the adapter (if held). The driver stays installed.
    pub fn close(&self) {
        if self.lock().adapter.take().is_some() {
            tracing::info!("已移除虚拟网卡 {VNIC_NAME}");
        }
    }

    /// Removes the adapter and asks Wintun to delete its driver. Returns a
    /// line for the user about the driver.
    pub fn uninstall(&self) -> anyhow::Result<String> {
        if !self.elevated {
            return Err(Coded::new(
                errcode::A_NOT_ELEVATED,
                "当前内核没有管理员权限，无法删除虚拟网卡。请通过 VeNet 服务操作",
            )
            .into());
        }
        self.close();
        let mut inner = self.lock();
        inner.error = None;
        match Self::api(&mut inner) {
            Ok(api) => Ok(delete_driver(&api)),
            // Without the DLL there is nothing more VeNet can remove.
            Err(e) => Ok(format!("没有加载 wintun.dll，未处理 Wintun 驱动（{e:#}）")),
        }
    }
}

fn delete_driver(api: &Api) -> String {
    if unsafe { (api.delete_driver)() } != 0 {
        tracing::info!("已请求删除 Wintun 驱动");
        "已删除虚拟网卡；没有其他程序使用时，Wintun 驱动也已删除".into()
    } else {
        let e = windows::core::Error::from(unsafe { GetLastError() }.to_hresult());
        tracing::info!("Wintun 驱动未删除：{e}");
        format!(
            "已删除虚拟网卡；Wintun 驱动未删除（{e}），可能仍被其他程序（例如 Clash 的 TUN）使用"
        )
    }
}

/// Service uninstall (the core is stopped, so the adapter is already gone):
/// remove the Wintun driver if VeNet installed the adapter.
pub fn uninstall_driver_standalone() -> anyhow::Result<String> {
    let api = Api::load()?;
    Ok(delete_driver(&api))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guid_format_matches_adapter_listing() {
        assert_eq!(guid_string(), "{6F1D3C2A-8B4E-4C59-9A61-5E0B7D2F4A10}");
    }

    #[test]
    fn debug_build_finds_bundled_dll() {
        // third_party/wintun/amd64/wintun.dll is in the source tree.
        assert!(find_dll().is_some(), "{:?}", dll_candidates());
    }

    #[test]
    fn dll_loads_and_exports_api() {
        // Loading needs no rights; nothing is created.
        let api = Api::load().unwrap();
        let _ = api.driver_version();
    }
}
