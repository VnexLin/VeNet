// Mirrors of the Rust types in crates/venet-common (api.rs, svc.rs) and the
// Tauri commands in app/src-tauri/src/lib.rs. Keep them in sync.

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
  | ({ type: "log" } & LogEntry);
