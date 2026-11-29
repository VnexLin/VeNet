// Mirrors of the Rust types in crates/venet-common (api.rs, svc.rs) and the
// Tauri commands in app/src-tauri/src/lib.rs. Keep them in sync.

import type { Problem } from "@/utils/errors";

export type ServiceState =
  | "not_installed"
  | "stopped"
  | "start_pending"
  | "stop_pending"
  | "running"
  | "continue_pending"
  | "pause_pending"
  | "paused"
  | "unknown";

export interface ServiceStatus {
  state: ServiceState;
  pid: number | null;
  start_type: "auto" | "manual" | "disabled" | "other" | null;
  binary_path: string | null;
  core_exe: string;
  core_exe_exists: boolean;
  path_mismatch: boolean;
}

export interface ControlEndpoint {
  base_url: string;
  ws_url: string;
  token: string;
}

export interface CommandResult {
  ok: boolean;
  message: string;
}

export interface Health {
  status: string;
  version: string;
  pid: number;
  uptime_secs: number;
  mode: "service" | "console";
  elevated: boolean;
  data_dir: string;
}

export type LogLevel = "ERROR" | "WARN" | "INFO" | "DEBUG" | "TRACE";

export interface LogEntry {
  seq: number;
  ts_ms: number;
  level: LogLevel;
  target: string;
  message: string;
}

export type CoreEvent =
  | { type: "hello"; version: string; pid: number }
  | { type: "heartbeat"; uptime_secs: number }
  | ({ type: "log" } & LogEntry)
  | ({ type: "stats" } & StatsSnapshot);

export interface OutboundRate {
  /** Registration id, or "direct" for the system-route fallback. */
  id: string;
  name: string;
  up_bps: number;
  down_bps: number;
  up_total: number;
  down_total: number;
  active: number;
  available: boolean;
  /** The last reachability probe through this exit succeeded. */
  healthy: boolean;
}

export interface StatsSnapshot {
  ts_ms: number;
  up_bps: number;
  down_bps: number;
  active: number;
  outbounds: OutboundRate[];
}

export interface ConnView {
  id: number;
  client: string;
  target: string;
  remote: string;
  outbound_id: string;
  outbound_name: string;
  started_ms: number;
  up: number;
  down: number;
}

export type TakeoverMode = "system" | "clash_verge" | "clash_mi" | "builtin";
export type Effective = "off" | "clash" | "system_proxy" | "kernel" | "blocked";

export interface EntryStatus {
  listen: string | null;
  running: boolean;
  error: string | null;
}

export interface ClashState {
  connected: boolean;
  endpoint: string | null;
  version: string | null;
  group_exists: boolean;
  current: string | null;
  error: string | null;
  checked_ms: number;
}

export interface SysProxyState {
  active: boolean;
  server: string | null;
  overridden: boolean;
  error: string | null;
}

export interface VergeState {
  installed: boolean;
  script_path: string | null;
  injected: boolean;
  error: string | null;
}

export interface Preflight {
  other_proxy: string | null;
  tun_default_route: string | null;
  clash_running: boolean;
  error: string | null;
}

export interface ClashSettings {
  controller: string;
  has_secret: boolean;
  group: string;
  target: string;
}

export interface TakeoverStatus {
  enabled: boolean;
  mode: TakeoverMode;
  effective: Effective;
  /** Why the takeover is not in effect (code from docs/ERRORS.md). */
  problem: Problem | null;
  port: number;
  entry: EntryStatus;
  clash: ClashState;
  sysproxy: SysProxyState;
  verge: VergeState | null;
  /** Takeover off, built-in mode: mihomo runs for the proxy panel only. */
  kernel_standby: boolean;
  clash_settings: ClashSettings;
}

// ---- adapters (crates/venet-core/src/adapters.rs, netif/*) ----

export type AdapterKind = "wlan" | "ethernet" | "usb_tether" | "virtual" | "other";
export type IpFamily = "v4" | "v6";

export interface IfAddr {
  addr: string;
  prefix: number;
}

export interface MetricState {
  metric: number;
  automatic: boolean;
}

export interface AdapterEntry {
  guid: string;
  luid: number;
  if_index: number;
  ipv6_if_index: number;
  name: string;
  description: string;
  if_type: number;
  up: boolean;
  hardware: boolean;
  mac: string | null;
  ipv4: IfAddr[];
  ipv6: IfAddr[];
  gateways_v4: string[];
  gateways_v6: string[];
  dns: string[];
  metric_v4: MetricState | null;
  metric_v6: MetricState | null;
  tx_speed_bps: number;
  rx_speed_bps: number;
  kind: AdapterKind;
  recommended: boolean;
  reasons: string[];
  block_reason: string | null;
  registered_id: string | null;
}

export interface MetricChange {
  guid: string;
  name: string;
  family: IpFamily;
  original: MetricState;
  applied: number;
}

export interface BoundInterface {
  guid: string;
  name: string;
  if_index: number;
  up: boolean;
  ipv4: IfAddr[];
  metric_v4: MetricState | null;
}

export interface RegisteredEntry {
  id: string;
  display_name: string;
  description: string;
  kind: AdapterKind;
  known_guids: string[];
  manage_metric: boolean;
  target_metric: number;
  registered_at_ms: number;
  enabled: boolean;
  metric_changes: MetricChange[];
  current: BoundInterface | null;
}

export interface DefaultRoute {
  if_index: number;
  name: string | null;
  registered: boolean;
}

export interface AdaptersView {
  adapters: AdapterEntry[];
  registered: RegisteredEntry[];
  pending_restores: MetricChange[];
  default_route: DefaultRoute | null;
  can_change_metric: boolean;
  scanned_at_ms: number;
}

/** Bundled mihomo ("内置内核"), GET /api/v1/kernel. */
export type ProxyMode = "rule" | "global" | "direct";

/** Mirrors mihomo's dns options; `key=a;b` lines for nameserver_policy and hosts. */
export interface DnsOverride {
  enabled: boolean;
  listen: string;
  enhanced_mode: "fake-ip" | "redir-host";
  fake_ip_range: string;
  fake_ip_range6: string;
  fake_ip_filter_mode: "blacklist" | "whitelist" | "rule";
  ipv6: boolean;
  prefer_h3: boolean;
  respect_rules: boolean;
  use_hosts: boolean;
  use_system_hosts: boolean;
  direct_nameserver_follow_policy: boolean;
  default_nameservers: string[];
  nameservers: string[];
  fallback: string[];
  proxy_server_nameservers: string[];
  direct_nameservers: string[];
  fake_ip_filter: string[];
  nameserver_policy: string[];
  fallback_geoip: boolean;
  fallback_geoip_code: string;
  fallback_ipcidr: string[];
  fallback_domain: string[];
  hosts: string[];
}

export interface RuleEdits {
  prepend: string[];
  append: string[];
  delete: string[];
}

/** GET /api/v1/kernel/profiles/{id}/outline */
export interface ProfileOutline {
  rules: string[];
  groups: string[];
  proxies: string[];
  edits: RuleEdits;
  is_remote: boolean;
}

/** Global extension: Merge YAML and JS script. */
export interface KernelExtension {
  merge: string;
  script: string;
}

export interface SubscriptionUsage {
  upload: number;
  download: number;
  total: number;
  /** Unix seconds; 0 = no expiry. */
  expire: number;
}

export interface ProfileEntry {
  id: string;
  name: string;
  url: string | null;
  updated_ms: number;
  usage: SubscriptionUsage | null;
  update_hours: number;
  /** Omitted when there are no edits. */
  rules?: RuleEdits;
}

export interface KernelStatus {
  exe_found: boolean;
  exe_path: string | null;
  version: string | null;
  running: boolean;
  pid: number | null;
  uptime_secs: number | null;
  recent_restarts: number;
  last_exit: string | null;
}

export interface KernelSettings {
  mixed_port: number;
  allow_lan: boolean;
  mode: ProxyMode;
  tun: boolean;
  dns: DnsOverride;
  bond_direct: boolean;
  bond_nodes: boolean;
}

export interface KernelView extends KernelSettings {
  status: KernelStatus;
  profiles: ProfileEntry[];
  active: string | null;
  can_tun: boolean;
}

/** Proxy panel (bundled mihomo), GET /api/v1/kernel/proxies. */
export interface PanelMember {
  name: string;
  /** Shadowsocks, Vmess, Selector, URLTest, Direct, ... */
  type: string;
  /** Last latency test in ms; 0 = failed; null = never tested. */
  delay: number | null;
  udp: boolean;
  /** For a member that is itself a group. */
  now: string | null;
}

export interface PanelGroup {
  name: string;
  type: string;
  now: string | null;
  selectable: boolean;
  members: PanelMember[];
}

export interface ProxiesView {
  mode: ProxyMode;
  groups: PanelGroup[];
}

export interface PanelRule {
  type: string;
  payload: string;
  proxy: string;
}

export interface PanelConn {
  id: string;
  network: string;
  target: string;
  process: string;
  chains: string[];
  rule: string;
  upload: number;
  download: number;
  /** RFC 3339 */
  start: string;
}

export interface PanelConns {
  upload_total: number;
  download_total: number;
  connections: PanelConn[];
}

/** VeNet's own virtual adapter (Wintun), GET /api/v1/vnic. */
export interface VnicStatus {
  name: string;
  /** `{XXXXXXXX-...}`, same format as AdapterEntry.guid. */
  guid: string;
  installed: boolean;
  present: boolean;
  if_index: number | null;
  dll_path: string | null;
  driver_version: string | null;
  can_manage: boolean;
  error: string | null;
}

export interface ActionResult {
  ok: boolean;
  message: string;
  details: string[];
}

export interface ProbeResult {
  ok: boolean;
  latency_ms: number | null;
  local: string;
  target: string | null;
  error: string | null;
}
