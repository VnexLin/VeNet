import { Cable, Network, Smartphone, Wifi, type LucideIcon } from "@lucide/vue";
import type { AdapterKind, MetricState } from "@/api/types";

export const KIND_LABEL: Record<AdapterKind, string> = {
  wlan: "WLAN",
  ethernet: "有线",
  usb_tether: "手机 USB 共享",
  virtual: "虚拟网卡",
  other: "其他",
};

export const KIND_ICON: Record<AdapterKind, LucideIcon> = {
  wlan: Wifi,
  ethernet: Cable,
  usb_tether: Smartphone,
  virtual: Network,
  other: Network,
};

export function formatMetric(m: MetricState | null | undefined): string {
  if (!m) return "—";
  return m.automatic ? `自动（${m.metric}）` : String(m.metric);
}

export function formatSpeed(bps: number): string {
  if (!bps || bps >= 2 ** 63) return "—";
  if (bps >= 1e9) return `${+(bps / 1e9).toFixed(1)} Gbps`;
  if (bps >= 1e6) return `${Math.round(bps / 1e6)} Mbps`;
  if (bps >= 1e3) return `${Math.round(bps / 1e3)} Kbps`;
  return `${bps} bps`;
}
