//! Read-only and start/stop access to the VeNet service through the SCM.
//!
//! Permissions: querying status/config is allowed for any interactive user by
//! the default service DACL. Start/stop are allowed for the user that installed
//! the service, because `venet-core install` adds an ACE for that user.
//! Install/uninstall live in `venet-core` and need administrator rights.

use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, ERROR_SERVICE_DOES_NOT_EXIST};
use windows::Win32::System::Services::{
    CloseServiceHandle, ControlService, OpenSCManagerW, OpenServiceW, QUERY_SERVICE_CONFIGW,
    QueryServiceConfigW, QueryServiceStatusEx, SC_HANDLE, SC_MANAGER_CONNECT,
    SC_STATUS_PROCESS_INFO, SERVICE_AUTO_START, SERVICE_CONTINUE_PENDING, SERVICE_CONTROL_STOP,
    SERVICE_DEMAND_START, SERVICE_DISABLED, SERVICE_PAUSE_PENDING, SERVICE_PAUSED,
    SERVICE_QUERY_CONFIG, SERVICE_QUERY_STATUS, SERVICE_RUNNING, SERVICE_START,
    SERVICE_START_PENDING, SERVICE_STATUS, SERVICE_STATUS_CURRENT_STATE, SERVICE_STATUS_PROCESS,
    SERVICE_STOP, SERVICE_STOP_PENDING, SERVICE_STOPPED, StartServiceW,
};
use windows::core::{HSTRING, PCWSTR};

use crate::SERVICE_NAME;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ServiceState {
    NotInstalled,
    Stopped,
    StartPending,
    StopPending,
    Running,
    ContinuePending,
    PausePending,
    Paused,
    Unknown,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServiceSnapshot {
    pub state: ServiceState,
    /// Process id while running.
    pub pid: Option<u32>,
    /// `auto` / `manual` / `disabled` / `other`
    pub start_type: Option<String>,
    /// Full command line registered with the SCM.
    pub binary_path: Option<String>,
}

impl ServiceSnapshot {
    fn not_installed() -> Self {
        Self {
            state: ServiceState::NotInstalled,
            pid: None,
            start_type: None,
            binary_path: None,
        }
    }
}

/// Owned SCM / service handle.
pub struct ScHandle(SC_HANDLE);
impl ScHandle {
    pub fn raw(&self) -> SC_HANDLE {
        self.0
    }
}
impl Drop for ScHandle {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseServiceHandle(self.0);
        }
    }
}

/// Opens the VeNet service with `access`. `Ok(None)` when it is not installed.
pub fn open_service(manager_access: u32, access: u32) -> windows::core::Result<Option<ScHandle>> {
    unsafe {
        let scm = ScHandle(OpenSCManagerW(
            PCWSTR::null(),
            PCWSTR::null(),
            manager_access,
        )?);
        match OpenServiceW(scm.0, &HSTRING::from(SERVICE_NAME), access) {
            Ok(h) => Ok(Some(ScHandle(h))),
            Err(e) if e.code() == ERROR_SERVICE_DOES_NOT_EXIST.to_hresult() => Ok(None),
            Err(e) => Err(e),
        }
    }
}

fn map_state(s: SERVICE_STATUS_CURRENT_STATE) -> ServiceState {
    match s {
        SERVICE_STOPPED => ServiceState::Stopped,
        SERVICE_START_PENDING => ServiceState::StartPending,
        SERVICE_STOP_PENDING => ServiceState::StopPending,
        SERVICE_RUNNING => ServiceState::Running,
        SERVICE_CONTINUE_PENDING => ServiceState::ContinuePending,
        SERVICE_PAUSE_PENDING => ServiceState::PausePending,
        SERVICE_PAUSED => ServiceState::Paused,
        _ => ServiceState::Unknown,
    }
}

/// Current state, pid, start type and binary path of the service.
pub fn query() -> windows::core::Result<ServiceSnapshot> {
    let Some(svc) = open_service(
        SC_MANAGER_CONNECT,
        SERVICE_QUERY_STATUS | SERVICE_QUERY_CONFIG,
    )?
    else {
        return Ok(ServiceSnapshot::not_installed());
    };
    unsafe {
        let mut status = SERVICE_STATUS_PROCESS::default();
        let mut needed = 0u32;
        QueryServiceStatusEx(
            svc.0,
            SC_STATUS_PROCESS_INFO,
            Some(std::slice::from_raw_parts_mut(
                (&mut status as *mut SERVICE_STATUS_PROCESS).cast::<u8>(),
                std::mem::size_of::<SERVICE_STATUS_PROCESS>(),
            )),
            &mut needed,
        )?;
        let state = map_state(status.dwCurrentState);

        let mut start_type = None;
        let mut binary_path = None;
        let mut size = 0u32;
        if let Err(e) = QueryServiceConfigW(svc.0, None, 0, &mut size)
            && e.code() == ERROR_INSUFFICIENT_BUFFER.to_hresult()
        {
            // u64 storage keeps QUERY_SERVICE_CONFIGW correctly aligned.
            let mut buf = vec![0u64; (size as usize).div_ceil(8)];
            let cfg = buf.as_mut_ptr() as *mut QUERY_SERVICE_CONFIGW;
            if QueryServiceConfigW(svc.0, Some(cfg), (buf.len() * 8) as u32, &mut size).is_ok() {
                let cfg = &*cfg;
                start_type = Some(
                    match cfg.dwStartType {
                        SERVICE_AUTO_START => "auto",
                        SERVICE_DEMAND_START => "manual",
                        SERVICE_DISABLED => "disabled",
                        _ => "other",
                    }
                    .to_string(),
                );
                binary_path = cfg.lpBinaryPathName.to_string().ok();
            }
        }

        Ok(ServiceSnapshot {
            state,
            pid: (status.dwProcessId != 0).then_some(status.dwProcessId),
            start_type,
            binary_path,
        })
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ControlError {
    #[error("服务未安装")]
    NotInstalled,
    #[error("{0}")]
    Win32(#[from] windows::core::Error),
}

/// Asks the SCM to start the service. Returns once the request is accepted.
pub fn start() -> Result<(), ControlError> {
    let svc = open_service(SC_MANAGER_CONNECT, SERVICE_START)?.ok_or(ControlError::NotInstalled)?;
    unsafe { StartServiceW(svc.0, None)? };
    Ok(())
}

/// Asks the SCM to stop the service. Returns once the request is accepted.
pub fn stop() -> Result<(), ControlError> {
    let svc = open_service(SC_MANAGER_CONNECT, SERVICE_STOP)?.ok_or(ControlError::NotInstalled)?;
    let mut status = SERVICE_STATUS::default();
    unsafe { ControlService(svc.0, SERVICE_CONTROL_STOP, &mut status)? };
    Ok(())
}
