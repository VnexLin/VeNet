//! Interface metric (跃点数) read/write via `GetIpInterfaceEntry` / `SetIpInterfaceEntry`.
//!
//! Permissions: reading needs none; writing needs administrator rights (the
//! service runs as SYSTEM). `SetIpInterfaceEntry` updates both the active and
//! the persistent store, so the value survives reboots and re-plugging the
//! same interface (same GUID).

use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_NOT_FOUND, NO_ERROR, WIN32_ERROR};
use windows::Win32::NetworkManagement::IpHelper::{
    GetIpInterfaceEntry, InitializeIpInterfaceEntry, MIB_IPINTERFACE_ROW, SetIpInterfaceEntry,
};
use windows::Win32::NetworkManagement::Ndis::NET_LUID_LH;
use windows::Win32::Networking::WinSock::{AF_INET, AF_INET6};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Family {
    V4,
    V6,
}

impl Family {
    pub fn label(self) -> &'static str {
        match self {
            Family::V4 => "IPv4",
            Family::V6 => "IPv6",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MetricState {
    /// Interface metric in effect (computed by Windows when `automatic`).
    pub metric: u32,
    pub automatic: bool,
}

impl std::fmt::Display for MetricState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.automatic {
            write!(f, "自动（{}）", self.metric)
        } else {
            write!(f, "{}", self.metric)
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum MetricError {
    #[error("该网卡没有启用 {0}")]
    NotFound(&'static str),
    #[error("修改跃点数需要管理员权限（请通过已安装的服务操作）")]
    AccessDenied,
    #[error("{0}")]
    Win32(windows::core::Error),
}

fn check(err: WIN32_ERROR, family: Family) -> Result<(), MetricError> {
    match err {
        NO_ERROR => Ok(()),
        ERROR_NOT_FOUND => Err(MetricError::NotFound(family.label())),
        ERROR_ACCESS_DENIED => Err(MetricError::AccessDenied),
        e => Err(MetricError::Win32(e.into())),
    }
}

fn row(luid: NET_LUID_LH, family: Family) -> MIB_IPINTERFACE_ROW {
    let mut row = MIB_IPINTERFACE_ROW::default();
    // SAFETY: initialises a caller-owned row.
    unsafe { InitializeIpInterfaceEntry(&mut row) };
    row.Family = match family {
        Family::V4 => AF_INET,
        Family::V6 => AF_INET6,
    };
    row.InterfaceLuid = luid;
    row
}

pub fn get(luid: NET_LUID_LH, family: Family) -> Result<MetricState, MetricError> {
    let mut r = row(luid, family);
    check(unsafe { GetIpInterfaceEntry(&mut r) }, family)?;
    Ok(MetricState {
        metric: r.Metric,
        automatic: r.UseAutomaticMetric,
    })
}

/// Sets a fixed metric, or switches back to automatic when `state.automatic`.
pub fn set(luid: NET_LUID_LH, family: Family, state: MetricState) -> Result<(), MetricError> {
    let mut r = row(luid, family);
    check(unsafe { GetIpInterfaceEntry(&mut r) }, family)?;
    r.UseAutomaticMetric = state.automatic;
    if !state.automatic {
        r.Metric = state.metric;
    }
    // SetIpInterfaceEntry rejects IPv4 rows with a non-zero SitePrefixLength.
    if family == Family::V4 {
        r.SitePrefixLength = 0;
    }
    check(unsafe { SetIpInterfaceEntry(&mut r) }, family)
}
