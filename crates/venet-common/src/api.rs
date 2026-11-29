//! JSON payloads of the control API that both sides need to agree on.
//! The TypeScript mirror lives in `app/src/api/types.ts`.

use serde::{Deserialize, Serialize};

/// `GET /api/v1/health`
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Health {
    pub status: String,
    pub version: String,
    pub pid: u32,
    pub uptime_secs: u64,
    /// `service` when run by the SCM, `console` when started with `venet-core run`.
    pub mode: String,
    /// Whether the core process holds administrator rights.
    pub elevated: bool,
    pub data_dir: String,
}

/// One log line, as returned by `GET /api/v1/logs` and pushed over WebSocket.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LogEntry {
    /// Monotonic sequence number, so the GUI can de-duplicate.
    pub seq: u64,
    /// Unix time in milliseconds.
    pub ts_ms: u64,
    /// `ERROR` / `WARN` / `INFO` / `DEBUG` / `TRACE`
    pub level: String,
    pub target: String,
    pub message: String,
}

/// Messages pushed from the core to the GUI over `GET /api/v1/ws`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Event {
    /// First message after connecting.
    Hello {
        version: String,
        pid: u32,
    },
    /// Sent every second; lets the GUI detect a stalled connection.
    Heartbeat {
        uptime_secs: u64,
    },
    Log(LogEntry),
    /// Traffic rates, sent once per second while the core runs.
    Stats(StatsSnapshot),
}

/// Per-exit traffic over the last sampling interval.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct OutboundRate {
    /// Registration id, or `direct` for the system-route fallback.
    pub id: String,
    pub name: String,
    pub up_bps: u64,
    pub down_bps: u64,
    pub up_total: u64,
    pub down_total: u64,
    pub active: u64,
    /// Whether the scheduler currently uses this exit.
    pub available: bool,
    /// The last reachability probe through this exit succeeded (or none failed yet).
    #[serde(default = "yes")]
    pub healthy: bool,
}

fn yes() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct StatsSnapshot {
    pub ts_ms: u64,
    pub up_bps: u64,
    pub down_bps: u64,
    pub active: u64,
    pub outbounds: Vec<OutboundRate>,
}

/// Result written by elevated one-shot commands (`install`, `uninstall`) to the
/// file named by `--result-file`, so the non-elevated GUI can show the reason
/// for a failure (stdout of an elevated process cannot be captured).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CommandResult {
    pub ok: bool,
    pub message: String,
}
