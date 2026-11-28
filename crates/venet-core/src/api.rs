//! Control API (HTTP + WebSocket, loopback only).
//!
//! Every request must carry the token from `control.json`, either as
//! `Authorization: Bearer <token>` or, for the WebSocket upgrade (browsers
//! cannot set headers there), as the `token` query parameter.
//!
//! Routes (all under `/api/v1`):
//! - `GET /health`         — liveness and basic process info
//! - `GET /logs?limit=N`   — recent log entries (max 1000)
//! - `GET /ws?token=...`   — event stream (`Event` JSON messages)
//! - `GET /adapters`       — discovered adapters, registrations, default route
//! - `POST /adapters/register`        — `{guid, manage_metric, target_metric?}`
//! - `POST /adapters/{id}/unregister` — unregister and restore metrics
//! - `POST /adapters/probe`           — `{guid}`: TCP probe through that adapter
//! - `GET /connections`               — live proxied connections
//! - `GET /proxy`, `PUT /proxy`       — SOCKS5 entry status / `{enabled, listen}`
//!
//! Errors are `{"error": "..."}` with status 400 (request) or 500 (internal).

use std::sync::Arc;
use std::time::Duration;

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, Query, Request, State};
use axum::http::{HeaderValue, Method, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use tokio::sync::broadcast::error::RecvError;
use tower_http::cors::CorsLayer;
use venet_common::api::{Event, Health, LogEntry};

use crate::adapters::{self, ActionResult, AdaptersView};
use crate::config::ProxyConfig;
use crate::conntrack::ConnView;
use crate::dialer::{self, ProbeResult};
use crate::logging;
use crate::netif::discover;
use crate::proxy::ProxyStatus;
use crate::runtime::AppState;

/// Error body for failed requests.
struct ApiError(StatusCode, String);

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.0, Json(serde_json::json!({ "error": self.1 }))).into_response()
    }
}

fn bad_request(e: anyhow::Error) -> ApiError {
    ApiError(StatusCode::BAD_REQUEST, format!("{e:#}"))
}

/// Runs blocking Win32 work off the async runtime.
async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> anyhow::Result<T> + Send + 'static,
) -> Result<T, ApiError> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| ApiError(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .map_err(bad_request)
}

async fn adapters_view(State(state): State<Arc<AppState>>) -> Result<Json<AdaptersView>, ApiError> {
    let m = state.adapters.clone();
    blocking(move || m.view()).await.map(Json)
}

#[derive(Deserialize)]
struct RegisterBody {
    guid: String,
    manage_metric: bool,
    target_metric: Option<u32>,
}

async fn adapters_register(
    State(state): State<Arc<AppState>>,
    Json(body): Json<RegisterBody>,
) -> Result<Json<ActionResult>, ApiError> {
    let st = state.clone();
    blocking(move || {
        let r = st
            .adapters
            .register(&body.guid, body.manage_metric, body.target_metric)?;
        st.refresh_outbounds_blocking()?;
        Ok(r)
    })
    .await
    .map(Json)
}

async fn adapters_unregister(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Result<Json<ActionResult>, ApiError> {
    let st = state.clone();
    blocking(move || {
        let r = st.adapters.unregister(&id)?;
        st.refresh_outbounds_blocking()?;
        Ok(r)
    })
    .await
    .map(Json)
}

async fn connections(State(state): State<Arc<AppState>>) -> Json<Vec<ConnView>> {
    Json(state.conns.list())
}

async fn proxy_get(State(state): State<Arc<AppState>>) -> Json<ProxyStatus> {
    Json(state.proxy.status().await)
}

async fn proxy_put(
    State(state): State<Arc<AppState>>,
    Json(body): Json<ProxyConfig>,
) -> Result<Json<ProxyStatus>, ApiError> {
    let cfg = ProxyConfig {
        enabled: body.enabled,
        listen: body.listen.trim().to_string(),
    };
    cfg.validate().map_err(bad_request)?;
    let m = state.adapters.clone();
    let saved = cfg.clone();
    blocking(move || m.set_proxy_config(saved)).await?;
    Ok(Json(state.proxy.apply(&cfg).await))
}

#[derive(Deserialize)]
struct ProbeBody {
    guid: String,
}

async fn adapters_probe(Json(body): Json<ProbeBody>) -> Result<Json<ProbeResult>, ApiError> {
    let (local, if_index) = blocking(move || {
        let list = discover::list()?;
        let a = list
            .iter()
            .find(|a| a.guid.eq_ignore_ascii_case(&body.guid))
            .ok_or_else(|| anyhow::anyhow!("找不到网卡 {}", body.guid))?;
        let local = adapters::probe_address(a)
            .ok_or_else(|| anyhow::anyhow!("{} 没有可用的 IPv4 地址", a.name))?;
        Ok((local, a.if_index))
    })
    .await?;
    Ok(Json(dialer::probe(local, if_index).await))
}

/// Origins allowed to call the API from a browser context: the Tauri WebView
/// (Windows serves the app from `http(s)://tauri.localhost`) and the Vite dev server.
const ALLOWED_ORIGINS: &[&str] = &[
    "http://tauri.localhost",
    "https://tauri.localhost",
    "http://localhost:1420",
    "http://127.0.0.1:1420",
];

pub fn router(state: Arc<AppState>) -> Router {
    let cors = CorsLayer::new()
        .allow_origin(
            ALLOWED_ORIGINS
                .iter()
                .map(|o| HeaderValue::from_static(o))
                .collect::<Vec<_>>(),
        )
        .allow_methods([Method::GET, Method::POST, Method::PUT, Method::DELETE])
        .allow_headers([header::AUTHORIZATION, header::CONTENT_TYPE])
        .max_age(Duration::from_secs(600));

    Router::new()
        .route("/api/v1/health", get(health))
        .route("/api/v1/logs", get(logs))
        .route("/api/v1/ws", get(ws))
        .route("/api/v1/adapters", get(adapters_view))
        .route("/api/v1/adapters/register", post(adapters_register))
        .route("/api/v1/adapters/probe", post(adapters_probe))
        .route(
            "/api/v1/adapters/{id}/unregister",
            post(adapters_unregister),
        )
        .route("/api/v1/connections", get(connections))
        .route("/api/v1/proxy", get(proxy_get).put(proxy_put))
        .layer(middleware::from_fn_with_state(state.clone(), auth))
        // CORS wraps auth, so preflight requests are answered without a token.
        .layer(cors)
        .with_state(state)
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

fn query_token(query: Option<&str>) -> Option<&str> {
    query?
        .split('&')
        .find_map(|pair| pair.strip_prefix("token="))
}

async fn auth(State(state): State<Arc<AppState>>, req: Request, next: Next) -> Response {
    let expected = state.control.token.as_bytes();
    let header_token = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "));
    let is_ws = req.uri().path() == "/api/v1/ws";
    let token = header_token.or_else(|| {
        if is_ws {
            query_token(req.uri().query())
        } else {
            None
        }
    });
    match token {
        Some(t) if constant_time_eq(t.as_bytes(), expected) => next.run(req).await,
        _ => (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({ "error": "unauthorized" })),
        )
            .into_response(),
    }
}

async fn health(State(state): State<Arc<AppState>>) -> Json<Health> {
    Json(Health {
        status: "ok".into(),
        version: venet_common::VERSION.into(),
        pid: std::process::id(),
        uptime_secs: state.started.elapsed().as_secs(),
        mode: state.mode.as_str().into(),
        elevated: state.elevated,
        data_dir: venet_common::paths::data_dir().display().to_string(),
    })
}

#[derive(Deserialize)]
struct LogsQuery {
    limit: Option<usize>,
}

async fn logs(Query(q): Query<LogsQuery>) -> Json<Vec<LogEntry>> {
    Json(logging::hub().recent(q.limit.unwrap_or(200).min(1000)))
}

async fn ws(State(state): State<Arc<AppState>>, upgrade: WebSocketUpgrade) -> Response {
    upgrade.on_upgrade(move |socket| ws_session(socket, state))
}

async fn send_event(socket: &mut WebSocket, event: &Event) -> bool {
    match serde_json::to_string(event) {
        Ok(text) => socket.send(Message::Text(text.into())).await.is_ok(),
        Err(_) => true,
    }
}

async fn ws_session(mut socket: WebSocket, state: Arc<AppState>) {
    tracing::debug!("控制台 WebSocket 已连接");
    let mut logs = logging::hub().subscribe();
    let mut stats = state.stats.clone();
    let mut heartbeat = tokio::time::interval(Duration::from_secs(1));
    heartbeat.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

    if !send_event(
        &mut socket,
        &Event::Hello {
            version: venet_common::VERSION.into(),
            pid: std::process::id(),
        },
    )
    .await
    {
        return;
    }
    loop {
        tokio::select! {
            _ = heartbeat.tick() => {
                let ev = Event::Heartbeat { uptime_secs: state.started.elapsed().as_secs() };
                if !send_event(&mut socket, &ev).await { break; }
            }
            changed = stats.changed() => {
                if changed.is_err() { break; }
                let snap = stats.borrow_and_update().clone();
                if !send_event(&mut socket, &Event::Stats(snap)).await { break; }
            }
            entry = logs.recv() => match entry {
                Ok(entry) => if !send_event(&mut socket, &Event::Log(entry)).await { break; },
                // Slow client: drop what it missed; it can re-fetch /logs.
                Err(RecvError::Lagged(_)) => continue,
                Err(RecvError::Closed) => break,
            },
            incoming = socket.recv() => match incoming {
                Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                Some(Ok(_)) => {}
            },
        }
    }
    tracing::debug!("控制台 WebSocket 已断开");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_parsing() {
        assert_eq!(query_token(Some("token=abc")), Some("abc"));
        assert_eq!(query_token(Some("x=1&token=abc")), Some("abc"));
        assert_eq!(query_token(Some("x=1")), None);
        assert_eq!(query_token(None), None);
        assert!(constant_time_eq(b"abc", b"abc"));
        assert!(!constant_time_eq(b"abc", b"abd"));
        assert!(!constant_time_eq(b"abc", b"ab"));
    }
}
