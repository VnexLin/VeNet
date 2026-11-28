//! Table of live proxied connections (for the GUI's connection list).

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Serialize;

#[derive(Debug)]
pub struct ConnInfo {
    pub id: u64,
    pub client: SocketAddr,
    /// What the client asked for (`host:port` or `ip:port`).
    pub target: String,
    /// Address actually connected to.
    pub remote: SocketAddr,
    pub outbound_id: String,
    pub outbound_name: String,
    pub started_ms: u64,
    pub up: AtomicU64,
    pub down: AtomicU64,
}

#[derive(Debug, Clone, Serialize)]
pub struct ConnView {
    pub id: u64,
    pub client: String,
    pub target: String,
    pub remote: String,
    pub outbound_id: String,
    pub outbound_name: String,
    pub started_ms: u64,
    pub up: u64,
    pub down: u64,
}

pub struct ConnTable {
    next_id: AtomicU64,
    map: Mutex<HashMap<u64, Arc<ConnInfo>>>,
}

/// Removes the connection from the table when dropped.
pub struct ConnGuard<'a> {
    table: &'a ConnTable,
    pub info: Arc<ConnInfo>,
}

impl Drop for ConnGuard<'_> {
    fn drop(&mut self) {
        self.table
            .map
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .remove(&self.info.id);
    }
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

impl ConnTable {
    pub fn new() -> Self {
        Self {
            next_id: AtomicU64::new(1),
            map: Mutex::new(HashMap::new()),
        }
    }

    /// Allocates an id for a connection that is still being set up.
    pub fn next_id(&self) -> u64 {
        self.next_id.fetch_add(1, Ordering::Relaxed)
    }

    pub fn insert(&self, info: ConnInfo) -> ConnGuard<'_> {
        let info = Arc::new(info);
        self.map
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .insert(info.id, info.clone());
        ConnGuard { table: self, info }
    }

    pub fn list(&self) -> Vec<ConnView> {
        let map = self.map.lock().unwrap_or_else(|p| p.into_inner());
        let mut out: Vec<ConnView> = map
            .values()
            .map(|c| ConnView {
                id: c.id,
                client: c.client.to_string(),
                target: c.target.clone(),
                remote: c.remote.to_string(),
                outbound_id: c.outbound_id.clone(),
                outbound_name: c.outbound_name.clone(),
                started_ms: c.started_ms,
                up: c.up.load(Ordering::Relaxed),
                down: c.down.load(Ordering::Relaxed),
            })
            .collect();
        out.sort_by_key(|c| std::cmp::Reverse(c.id));
        out
    }
}
