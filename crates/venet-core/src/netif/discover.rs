//! Network adapter enumeration via `GetAdaptersAddresses` + `GetIfEntry2`.
//!
//! Permissions: none (read-only queries available to any user).

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use serde::Serialize;
use windows::Win32::Foundation::{ERROR_BUFFER_OVERFLOW, ERROR_NO_DATA, NO_ERROR, WIN32_ERROR};
use windows::Win32::NetworkManagement::IpHelper::{
    GAA_FLAG_INCLUDE_GATEWAYS, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_MULTICAST,
    GetAdaptersAddresses, GetBestInterfaceEx, GetIfEntry2, IP_ADAPTER_ADDRESSES_LH, MIB_IF_ROW2,
};
use windows::Win32::NetworkManagement::Ndis::{IfOperStatusUp, NET_LUID_LH};
use windows::Win32::Networking::WinSock::{
    AF_INET, AF_INET6, AF_UNSPEC, SOCKADDR, SOCKADDR_IN, SOCKADDR_IN6, SOCKET_ADDRESS,
};

use super::metric::{self, Family, MetricState};

#[derive(Debug, Clone, Serialize)]
pub struct IfAddr {
    pub addr: IpAddr,
    pub prefix: u8,
}

#[derive(Debug, Clone, Serialize)]
pub struct AdapterInfo {
    /// Interface GUID, e.g. `{4D36E972-...}` (stable across renames).
    pub guid: String,
    pub luid: u64,
    pub if_index: u32,
    pub ipv6_if_index: u32,
    /// Friendly name (`WLAN`, `Ethernet 2`); may change after re-plugging.
    pub name: String,
    pub description: String,
    /// IANA ifType: 6 = Ethernet, 71 = 802.11, 131 = tunnel, 53 = proprietary virtual.
    pub if_type: u32,
    pub up: bool,
    /// `HardwareInterface` flag from `MIB_IF_ROW2`.
    pub hardware: bool,
    pub mac: Option<String>,
    pub ipv4: Vec<IfAddr>,
    /// Global IPv6 addresses only (link-local omitted).
    pub ipv6: Vec<IfAddr>,
    pub gateways_v4: Vec<Ipv4Addr>,
    pub gateways_v6: Vec<Ipv6Addr>,
    pub dns: Vec<IpAddr>,
    pub metric_v4: Option<MetricState>,
    pub metric_v6: Option<MetricState>,
    pub tx_speed_bps: u64,
    pub rx_speed_bps: u64,
}

impl AdapterInfo {
    /// IPv4 addresses that can actually be used (APIPA 169.254/16 excluded).
    pub fn usable_ipv4(&self) -> impl Iterator<Item = Ipv4Addr> + '_ {
        self.ipv4.iter().filter_map(|a| match a.addr {
            IpAddr::V4(v4) if !v4.is_link_local() && !v4.is_unspecified() => Some(v4),
            _ => None,
        })
    }

    pub fn luid(&self) -> NET_LUID_LH {
        NET_LUID_LH { Value: self.luid }
    }
}

unsafe fn sockaddr_ip(sa: &SOCKET_ADDRESS) -> Option<(IpAddr, u32)> {
    if sa.lpSockaddr.is_null() {
        return None;
    }
    unsafe {
        let family = (*sa.lpSockaddr).sa_family;
        if family == AF_INET {
            let s = &*(sa.lpSockaddr as *const SOCKADDR_IN);
            // S_addr is stored in network byte order; its in-memory bytes are the octets.
            Some((
                IpAddr::V4(Ipv4Addr::from(s.sin_addr.S_un.S_addr.to_ne_bytes())),
                0,
            ))
        } else if family == AF_INET6 {
            let s = &*(sa.lpSockaddr as *const SOCKADDR_IN6);
            Some((
                IpAddr::V6(Ipv6Addr::from(s.sin6_addr.u.Byte)),
                s.Anonymous.sin6_scope_id,
            ))
        } else {
            None
        }
    }
}

fn is_global_v6(v6: &Ipv6Addr) -> bool {
    let seg0 = v6.segments()[0];
    !v6.is_loopback() && !v6.is_unspecified() && (seg0 & 0xffc0) != 0xfe80
}

fn hardware_flag(luid: NET_LUID_LH) -> bool {
    let mut row = MIB_IF_ROW2 {
        InterfaceLuid: luid,
        ..Default::default()
    };
    // SAFETY: row is a valid, initialised MIB_IF_ROW2 with the LUID set.
    let err = unsafe { GetIfEntry2(&mut row) };
    // Bit 0 of InterfaceAndOperStatusFlags is HardwareInterface.
    err == NO_ERROR && (row.InterfaceAndOperStatusFlags._bitfield & 0x01) != 0
}

/// Enumerates all adapters the IP stack knows about (up or down).
pub fn list() -> windows::core::Result<Vec<AdapterInfo>> {
    let flags = GAA_FLAG_INCLUDE_GATEWAYS | GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST;
    let mut size: u32 = 32 * 1024;
    let mut buf: Vec<u64>;
    loop {
        // u64 storage keeps IP_ADAPTER_ADDRESSES_LH correctly aligned.
        buf = vec![0u64; (size as usize).div_ceil(8)];
        let ret = unsafe {
            GetAdaptersAddresses(
                AF_UNSPEC.0 as u32,
                flags,
                None,
                Some(buf.as_mut_ptr().cast()),
                &mut size,
            )
        };
        match WIN32_ERROR(ret) {
            NO_ERROR => break,
            ERROR_BUFFER_OVERFLOW => continue,
            ERROR_NO_DATA => return Ok(Vec::new()),
            e => return Err(e.into()),
        }
    }

    let mut out = Vec::new();
    let mut cur = buf.as_ptr() as *const IP_ADAPTER_ADDRESSES_LH;
    while !cur.is_null() {
        // SAFETY: walking the linked list returned by GetAdaptersAddresses within `buf`.
        let a = unsafe { &*cur };
        cur = a.Next;

        let mut ipv4 = Vec::new();
        let mut ipv6 = Vec::new();
        let mut u = a.FirstUnicastAddress;
        while !u.is_null() {
            let ua = unsafe { &*u };
            u = ua.Next;
            match unsafe { sockaddr_ip(&ua.Address) } {
                Some((ip @ IpAddr::V4(_), _)) => ipv4.push(IfAddr {
                    addr: ip,
                    prefix: ua.OnLinkPrefixLength,
                }),
                Some((IpAddr::V6(v6), _)) if is_global_v6(&v6) => ipv6.push(IfAddr {
                    addr: IpAddr::V6(v6),
                    prefix: ua.OnLinkPrefixLength,
                }),
                _ => {}
            }
        }

        let mut gateways_v4 = Vec::new();
        let mut gateways_v6 = Vec::new();
        let mut g = a.FirstGatewayAddress;
        while !g.is_null() {
            let ga = unsafe { &*g };
            g = ga.Next;
            match unsafe { sockaddr_ip(&ga.Address) } {
                Some((IpAddr::V4(v4), _)) if !v4.is_unspecified() => gateways_v4.push(v4),
                Some((IpAddr::V6(v6), _)) if !v6.is_unspecified() => gateways_v6.push(v6),
                _ => {}
            }
        }

        let mut dns = Vec::new();
        let mut d = a.FirstDnsServerAddress;
        while !d.is_null() {
            let da = unsafe { &*d };
            d = da.Next;
            if let Some((ip, _)) = unsafe { sockaddr_ip(&da.Address) } {
                dns.push(ip);
            }
        }

        let mac_len = (a.PhysicalAddressLength as usize).min(a.PhysicalAddress.len());
        let mac = (mac_len > 0).then(|| {
            a.PhysicalAddress[..mac_len]
                .iter()
                .map(|b| format!("{b:02X}"))
                .collect::<Vec<_>>()
                .join("-")
        });

        let luid = a.Luid;
        let info = AdapterInfo {
            guid: unsafe { a.AdapterName.to_string() }
                .unwrap_or_default()
                .to_uppercase(),
            luid: unsafe { luid.Value },
            if_index: unsafe { a.Anonymous1.Anonymous.IfIndex },
            ipv6_if_index: a.Ipv6IfIndex,
            name: unsafe { a.FriendlyName.to_string() }.unwrap_or_default(),
            description: unsafe { a.Description.to_string() }.unwrap_or_default(),
            if_type: a.IfType,
            up: a.OperStatus == IfOperStatusUp,
            hardware: hardware_flag(luid),
            mac,
            ipv4,
            ipv6,
            gateways_v4,
            gateways_v6,
            dns,
            metric_v4: metric::get(luid, Family::V4).ok(),
            metric_v6: metric::get(luid, Family::V6).ok(),
            tx_speed_bps: a.TransmitLinkSpeed,
            rx_speed_bps: a.ReceiveLinkSpeed,
        };
        out.push(info);
    }
    Ok(out)
}

/// Interface index the routing table currently picks for `dest` (default route check).
pub fn best_interface_v4(dest: Ipv4Addr) -> Option<u32> {
    let mut sa = SOCKADDR_IN {
        sin_family: AF_INET,
        ..Default::default()
    };
    sa.sin_addr.S_un.S_addr = u32::from_ne_bytes(dest.octets());
    let mut index = 0u32;
    let ret =
        unsafe { GetBestInterfaceEx(&sa as *const SOCKADDR_IN as *const SOCKADDR, &mut index) };
    (ret == NO_ERROR.0).then_some(index)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Read-only: enumerates the adapters of the machine running the tests.
    #[test]
    fn lists_adapters() {
        let list = list().expect("GetAdaptersAddresses");
        assert!(!list.is_empty());
        for a in &list {
            assert!(
                a.guid.starts_with('{') && a.guid.ends_with('}'),
                "{}",
                a.guid
            );
            assert!(a.if_index != 0 || a.ipv6_if_index != 0);
        }
    }
}
