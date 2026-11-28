//! Adapter classification and eligibility (PROJECT_PLAN §5.1).
//!
//! Decisions are made from interface attributes first (ifType, the
//! HardwareInterface flag, state, addresses, gateway). The name/description
//! blacklist is only a fallback for virtual adapters that claim to be hardware.

use serde::Serialize;

use super::discover::AdapterInfo;

pub const IF_TYPE_ETHERNET: u32 = 6;
pub const IF_TYPE_WLAN: u32 = 71;
pub const IF_TYPE_PROP_VIRTUAL: u32 = 53;
pub const IF_TYPE_TUNNEL: u32 = 131;
pub const IF_TYPE_LOOPBACK: u32 = 24;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AdapterKind {
    Wlan,
    Ethernet,
    /// Phone USB tethering (RNDIS / Apple Mobile Device Ethernet).
    UsbTether,
    Virtual,
    Other,
}

/// Fallback blacklist (lower-case substrings of name or description).
const VIRTUAL_KEYWORDS: &[&str] = &[
    "mihomo",
    "meta tunnel",
    "clash",
    "wintun",
    "tun2socks",
    "sing-box",
    "tailscale",
    "zerotier",
    "wireguard",
    "openvpn",
    "tap-windows",
    "sangfor",
    "vmware",
    "virtualbox",
    "hyper-v",
    "vethernet",
    "npcap",
    "loopback",
    "teredo",
    "6to4",
    "isatap",
    "bluetooth",
];

const TETHER_KEYWORDS: &[&str] = &["remote ndis", "rndis", "apple mobile device ethernet"];

#[derive(Debug, Clone, Serialize)]
pub struct Verdict {
    pub kind: AdapterKind,
    /// Passes every rule; shown as "推荐".
    pub recommended: bool,
    /// Why it is not recommended (empty when recommended).
    pub reasons: Vec<String>,
    /// `None` when registration is allowed; otherwise why it is blocked.
    /// Virtual adapters are blocked outright: binding to a TUN would create a loop.
    pub block_reason: Option<String>,
}

fn keyword_hit<'a>(a: &AdapterInfo, list: &'a [&'a str]) -> Option<&'a str> {
    let name = a.name.to_lowercase();
    let desc = a.description.to_lowercase();
    list.iter()
        .copied()
        .find(|k| name.contains(k) || desc.contains(k))
}

fn if_type_label(t: u32) -> &'static str {
    match t {
        IF_TYPE_ETHERNET => "以太网",
        IF_TYPE_WLAN => "WLAN",
        IF_TYPE_TUNNEL => "隧道",
        IF_TYPE_PROP_VIRTUAL => "专有虚拟网卡",
        IF_TYPE_LOOPBACK => "环回",
        _ => "其他",
    }
}

pub fn kind_of(a: &AdapterInfo) -> AdapterKind {
    let type_ok = a.if_type == IF_TYPE_ETHERNET || a.if_type == IF_TYPE_WLAN;
    if !type_ok || !a.hardware || keyword_hit(a, VIRTUAL_KEYWORDS).is_some() {
        return AdapterKind::Virtual;
    }
    if keyword_hit(a, TETHER_KEYWORDS).is_some() {
        return AdapterKind::UsbTether;
    }
    match a.if_type {
        IF_TYPE_WLAN => AdapterKind::Wlan,
        IF_TYPE_ETHERNET => AdapterKind::Ethernet,
        _ => AdapterKind::Other,
    }
}

pub fn classify(a: &AdapterInfo) -> Verdict {
    let kind = kind_of(a);
    let mut reasons = Vec::new();
    let mut block_reason = None;

    if a.if_type != IF_TYPE_ETHERNET && a.if_type != IF_TYPE_WLAN {
        let r = format!(
            "接口类型为{}（ifType {}），不是以太网或 WLAN",
            if_type_label(a.if_type),
            a.if_type
        );
        block_reason = Some(r.clone());
        reasons.push(r);
    }
    if !a.hardware {
        let r = "不是硬件网卡".to_string();
        block_reason.get_or_insert_with(|| r.clone());
        reasons.push(r);
    }
    if let Some(k) = keyword_hit(a, VIRTUAL_KEYWORDS) {
        let r = format!("名称匹配虚拟网卡规则“{k}”");
        block_reason.get_or_insert_with(|| r.clone());
        reasons.push(r);
    }
    if !a.up {
        reasons.push("未连接".into());
    } else {
        if a.usable_ipv4().next().is_none() {
            reasons.push("没有可用的 IPv4 地址".into());
        }
        if a.gateways_v4.is_empty() {
            reasons.push("没有 IPv4 默认网关".into());
        }
    }

    Verdict {
        kind,
        recommended: reasons.is_empty(),
        reasons,
        block_reason,
    }
}

/// Strips the `#2` instance suffix Windows adds to repeated device names, so a
/// re-plugged phone can be recognised again.
pub fn normalize_description(desc: &str) -> String {
    let d = desc.trim();
    let base = match d.rfind(" #") {
        Some(i) if d[i + 2..].chars().all(|c| c.is_ascii_digit()) && i + 2 < d.len() => &d[..i],
        _ => d,
    };
    base.trim().to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::netif::discover::IfAddr;

    fn adapter(name: &str, desc: &str, if_type: u32, hardware: bool) -> AdapterInfo {
        AdapterInfo {
            guid: "{00000000-0000-0000-0000-000000000000}".into(),
            luid: 1,
            if_index: 1,
            ipv6_if_index: 1,
            name: name.into(),
            description: desc.into(),
            if_type,
            up: true,
            hardware,
            mac: None,
            ipv4: vec![IfAddr {
                addr: "10.46.118.98".parse().unwrap(),
                prefix: 24,
            }],
            ipv6: vec![],
            gateways_v4: vec!["10.46.118.1".parse().unwrap()],
            gateways_v6: vec![],
            dns: vec![],
            metric_v4: None,
            metric_v6: None,
            tx_speed_bps: 0,
            rx_speed_bps: 0,
        }
    }

    #[test]
    fn classifies_known_adapters() {
        let wlan = classify(&adapter("WLAN", "Intel(R) Wi-Fi 6E AX210 160MHz", 71, true));
        assert_eq!(wlan.kind, AdapterKind::Wlan);
        assert!(wlan.recommended);

        let usb = classify(&adapter(
            "Ethernet",
            "Remote NDIS based Internet Sharing Device #2",
            6,
            true,
        ));
        assert_eq!(usb.kind, AdapterKind::UsbTether);
        assert!(usb.recommended);

        let tun = classify(&adapter("Mihomo", "Meta Tunnel", 53, false));
        assert_eq!(tun.kind, AdapterKind::Virtual);
        assert!(tun.block_reason.is_some());

        let vmware = classify(&adapter(
            "VMware Network Adapter VMnet8",
            "VMware Virtual Ethernet Adapter for VMnet8",
            6,
            false,
        ));
        assert!(vmware.block_reason.is_some());

        // Claims to be hardware but the name says otherwise.
        let sangfor = classify(&adapter(
            "以太网 2",
            "Sangfor SSL VPN CS Support System VNIC",
            6,
            true,
        ));
        assert_eq!(sangfor.kind, AdapterKind::Virtual);
        assert!(sangfor.block_reason.is_some());
    }

    #[test]
    fn apipa_is_not_usable() {
        let mut a = adapter(
            "Ethernet",
            "Remote NDIS based Internet Sharing Device",
            6,
            true,
        );
        a.ipv4 = vec![IfAddr {
            addr: "169.254.10.2".parse().unwrap(),
            prefix: 16,
        }];
        let v = classify(&a);
        assert!(!v.recommended);
        assert!(v.block_reason.is_none());
    }

    #[test]
    fn normalizes_instance_suffix() {
        assert_eq!(
            normalize_description("Remote NDIS based Internet Sharing Device #2"),
            "remote ndis based internet sharing device"
        );
        assert_eq!(
            normalize_description("Remote NDIS based Internet Sharing Device"),
            "remote ndis based internet sharing device"
        );
        assert_eq!(normalize_description("Card #A"), "card #a");
    }
}
