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

export type TakeoverMode = "system" | "clash_verge" | "clash_mi";
export type Effective = "off" | "clash" | "system_proxy" | "blocked";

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
