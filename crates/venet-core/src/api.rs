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
//! - `POST /adapters/{id}/enable`     — `{enabled}`: use / stop using a registration
//! - `GET /connections`               — live proxied connections
//! - `GET /takeover`, `PUT /takeover` — "接管网络" status / `{enabled}`
//! - `PUT /settings/port`             — `{port}` of the SOCKS5 entry (127.0.0.1)
//! - `PUT /settings/clash`            — `{controller, secret?, group, target}`
//! - `PUT /settings/mode`             — `{mode}`: system / clash_verge / clash_mi
//! - `POST /clash/test`               — check the Clash (mihomo) controller
//! - `GET /clash/script?dialer=`      — stand-alone link script (text)
//! - `GET /takeover/preflight`        — conflicts to confirm before system mode
//! - `POST /shutdown`                 — graceful stop (console mode only)
//! - `GET /kernel`                    — bundled mihomo: status, settings, subscriptions
//! - `PUT /kernel/settings`           — port, LAN, mode, TUN, DNS override, bonding
//! - `POST /kernel/profiles`          — add a subscription ({name, url} or {name, content})
//! - `POST /kernel/profiles/{id}/{update|activate|delete}`
//! - `GET /kernel/profiles/{id}/outline`, `PUT …/rules`, `GET|PUT …/content` — rule edits, raw text
//! - `GET|PUT /kernel/extend`         — global extension config (YAML) and script (JS)
//! - `GET /kernel/preview`            — final mihomo config (secret masked)
//! - `GET /kernel/proxies`            — proxy groups and nodes (with last latency)
//! - `POST /kernel/proxies/select`    — {group, name}
//! - `POST /kernel/delay`             — {name} or {group}: latency test → {name: ms}
//! - `PUT /kernel/mode`               — {mode}: rule / global / direct, applied live
//! - `GET /kernel/rules`, `GET /kernel/connections`, `POST /kernel/connections/close` {id?}
//! - `GET /vnic`                      — VeNet's virtual adapter (Wintun)
//! - `POST /vnic/install`             — create it (re-created on every start)
//! - `POST /vnic/uninstall`           — remove it and, if unused, the Wintun driver
//!
//! Errors are `{"code": "VN-A…", "error": "..."}` with status 400 (request) or
//! 500 (internal); codes are documented in docs/ERRORS.md.

use std::sync::Arc;
use std::time::Duration;

use anyhow::Context;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, Query, Request, State};
use axum::http::{HeaderValue, Method, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use tokio::sync::broadcast::error::RecvError;
use tower_http::cors::CorsLayer;
use venet_common::api::{Event, Health, LogEntry};
use venet_common::errcode::{self, Coded};

use crate::adapters::{self, ActionResult, AdaptersView};
use crate::config::ProxyConfig;
use crate::conntrack::ConnView;
use crate::dialer::{self, ProbeResult};
use crate::logging;
use crate::netif::discover;
use crate::runtime::AppState;
use crate::takeover::{ClashState, Preflight, TakeoverStatus};
use crate::vnic::VnicStatus;

/// Error body for failed requests: `{"code": "VN-A…", "error": "…"}`
/// (codes are listed in docs/ERRORS.md).
struct ApiError(StatusCode, &'static str, String);

impl ApiError {
    fn bad(code: &'static str, message: impl Into<String>) -> Self {
        Self(StatusCode::BAD_REQUEST, code, message.into())
    }

    fn internal(message: impl Into<String>) -> Self {
        Self(
            StatusCode::INTERNAL_SERVER_ERROR,
            errcode::A_INTERNAL,
            message.into(),
        )
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (
            self.0,
            Json(serde_json::json!({ "code": self.1, "error": self.2 })),
        )
            .into_response()
    }
}

/// The code attached to `e` (outermost first), if any.
fn code_of(e: &anyhow::Error) -> Option<&'static str> {
    e.downcast_ref::<Coded>()
        .or_else(|| e.chain().find_map(|c| c.downcast_ref::<Coded>()))
        .map(|c| c.code)
}

fn bad_request(e: anyhow::Error) -> ApiError {
    ApiError::bad(
        code_of(&e).unwrap_or(errcode::A_BAD_REQUEST),
        format!("{e:#}"),
    )
}

fn bad_request_as(code: &'static str) -> impl Fn(anyhow::Error) -> ApiError {
    move |e| ApiError::bad(code_of(&e).unwrap_or(code), format!("{e:#}"))
}

/// Runs blocking Win32 work off the async runtime.
async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> anyhow::Result<T> + Send + 'static,
) -> Result<T, ApiError> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| ApiError::internal(e.to_string()))?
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

async fn takeover_get(State(state): State<Arc<AppState>>) -> Json<TakeoverStatus> {
    Json(state.takeover.status().await)
}

#[derive(Deserialize)]
struct TakeoverBody {
    enabled: bool,
}

async fn takeover_put(
    State(state): State<Arc<AppState>>,
    Json(body): Json<TakeoverBody>,
) -> Result<Json<TakeoverStatus>, ApiError> {
    let m = state.adapters.clone();
    blocking(move || m.update_config(|c| c.takeover = body.enabled)).await?;
    tracing::info!("接管网络已{}", if body.enabled { "开启" } else { "关闭" });
    Ok(Json(state.takeover.apply().await))
}

#[derive(Deserialize)]
struct PortBody {
    port: u16,
}

async fn port_put(
    State(state): State<Arc<AppState>>,
    Json(body): Json<PortBody>,
) -> Result<Json<TakeoverStatus>, ApiError> {
    let proxy = ProxyConfig { port: body.port };
    proxy
        .listen_addr()
        .map_err(bad_request_as(errcode::A_PORT))?;
    let m = state.adapters.clone();
    blocking(move || m.update_config(|c| c.proxy = proxy)).await?;
    Ok(Json(state.takeover.apply().await))
}

#[derive(Deserialize)]
struct ModeBody {
    mode: crate::config::TakeoverMode,
}

async fn mode_put(
    State(state): State<Arc<AppState>>,
    Json(body): Json<ModeBody>,
) -> Result<Json<TakeoverStatus>, ApiError> {
    let m = state.adapters.clone();
    blocking(move || m.update_config(|c| c.mode = body.mode)).await?;
    Ok(Json(state.takeover.apply().await))
}

#[derive(Deserialize)]
struct ClashBody {
    controller: String,
    /// `None` keeps the stored secret.
    secret: Option<String>,
    group: String,
    target: String,
}

async fn clash_put(
    State(state): State<Arc<AppState>>,
    Json(body): Json<ClashBody>,
) -> Result<Json<TakeoverStatus>, ApiError> {
    let controller = body.controller.trim().to_string();
    if !controller.is_empty() {
        crate::mihomo::resolve_endpoint(&controller, &[])
            .map_err(bad_request_as(errcode::A_CONTROLLER))?;
    }
    let group = body.group.trim().to_string();
    let target = body.target.trim().to_string();
    if group.is_empty() || target.is_empty() {
        return Err(ApiError::bad(errcode::A_GROUP_EMPTY, "策略组名称不能为空"));
    }
    let m = state.adapters.clone();
    blocking(move || {
        m.update_config(|c| {
            c.clash.controller = controller;
            if let Some(s) = body.secret {
                c.clash.secret = s.trim().to_string();
            }
            c.clash.group = group;
            c.clash.target = target;
        })
    })
    .await?;
    Ok(Json(state.takeover.apply().await))
}

async fn clash_test(State(state): State<Arc<AppState>>) -> Json<ClashState> {
    Json(state.takeover.test_clash().await)
}

fn vnic_view(state: &AppState) -> crate::vnic::VnicStatus {
    state.vnic.status(state.adapters.config().vnic_installed)
}

async fn vnic_get(State(state): State<Arc<AppState>>) -> Result<Json<VnicStatus>, ApiError> {
    let st = state.clone();
    blocking(move || Ok(vnic_view(&st))).await.map(Json)
}

/// Creates VeNet's virtual adapter and remembers it (re-created on start).
async fn vnic_install(State(state): State<Arc<AppState>>) -> Result<Json<ActionResult>, ApiError> {
    let st = state.clone();
    blocking(move || {
        st.vnic.ensure()?;
        st.adapters.update_config(|c| c.vnic_installed = true)?;
        let v = vnic_view(&st);
        Ok(ActionResult {
            ok: true,
            message: format!("已安装虚拟网卡 {}", v.name),
            details: v
                .driver_version
                .map(|d| vec![format!("Wintun 驱动版本 {d}")])
                .unwrap_or_default(),
        })
    })
    .await
    .map(Json)
}

/// Removes VeNet's virtual adapter and (when unused) the Wintun driver.
async fn vnic_uninstall(
    State(state): State<Arc<AppState>>,
) -> Result<Json<ActionResult>, ApiError> {
    let st = state.clone();
    blocking(move || {
        let line = st.vnic.uninstall()?;
        st.adapters.update_config(|c| c.vnic_installed = false)?;
        Ok(ActionResult {
            ok: true,
            message: format!("已删除虚拟网卡 {}", crate::vnic::VNIC_NAME),
            details: vec![line],
        })
    })
    .await
    .map(Json)
}

// ---------------------------------------------------------- 内置内核 ----

#[derive(Serialize)]
struct KernelView {
    status: crate::kernel::KernelStatus,
    mixed_port: u16,
    allow_lan: bool,
    mode: crate::profile::ProxyMode,
    tun: bool,
    dns: crate::profile::DnsOverride,
    bond_direct: bool,
    bond_nodes: bool,
    profiles: Vec<crate::config::ProfileEntry>,
    active: Option<String>,
    /// TUN needs the service (administrator / SYSTEM).
    can_tun: bool,
}

async fn kernel_view(state: &AppState) -> KernelView {
    let k = state.adapters.config().kernel;
    KernelView {
        status: state.kernel.status().await,
        mixed_port: k.mixed_port,
        allow_lan: k.allow_lan,
        mode: k.mode,
        tun: k.tun,
        dns: k.dns,
        bond_direct: k.bond_direct,
        bond_nodes: k.bond_nodes,
        profiles: k.profiles,
        active: k.active,
        can_tun: state.elevated,
    }
}

async fn kernel_get(State(state): State<Arc<AppState>>) -> Json<KernelView> {
    Json(kernel_view(&state).await)
}

#[derive(Deserialize)]
struct KernelSettingsBody {
    mixed_port: u16,
    allow_lan: bool,
    mode: crate::profile::ProxyMode,
    tun: bool,
    dns: crate::profile::DnsOverride,
    bond_direct: bool,
    bond_nodes: bool,
}

async fn kernel_settings_put(
    State(state): State<Arc<AppState>>,
    Json(b): Json<KernelSettingsBody>,
) -> Result<Json<KernelView>, ApiError> {
    if b.mixed_port < 1024 {
        return Err(ApiError::bad(errcode::A_PORT, "端口需在 1024–65535 之间"));
    }
    let cfg = state.adapters.config();
    let control_port = state
        .control
        .listen
        .rsplit(':')
        .next()
        .and_then(|p| p.parse::<u16>().ok());
    if b.mixed_port == cfg.proxy.port || Some(b.mixed_port) == control_port {
        return Err(ApiError::bad(
            errcode::A_PORT,
            format!("端口 {} 已被 VeNet 自己使用，请换一个", b.mixed_port),
        ));
    }
    if b.dns.enabled && b.dns.nameservers.iter().all(|s| s.trim().is_empty()) {
        return Err(ApiError::bad(
            errcode::A_BAD_REQUEST,
            "启用 DNS 覆写时至少要填写一个 DNS 服务器",
        ));
    }
    if !matches!(b.dns.enhanced_mode.as_str(), "fake-ip" | "redir-host") {
        return Err(ApiError::bad(
            errcode::A_BAD_REQUEST,
            "DNS 模式只能是 fake-ip 或 redir-host",
        ));
    }
    let m = state.adapters.clone();
    blocking(move || {
        m.update_config(|c| {
            let k = &mut c.kernel;
            k.mixed_port = b.mixed_port;
            k.allow_lan = b.allow_lan;
            k.mode = b.mode;
            k.tun = b.tun;
            k.dns = crate::profile::DnsOverride {
                nameservers: clean_list(b.dns.nameservers),
                default_nameservers: clean_list(b.dns.default_nameservers),
                ..b.dns
            };
            k.bond_direct = b.bond_direct;
            k.bond_nodes = b.bond_nodes;
        })
    })
    .await?;
    state.takeover.apply().await;
    Ok(Json(kernel_view(&state).await))
}

fn clean_list(v: Vec<String>) -> Vec<String> {
    v.into_iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

#[derive(Deserialize)]
struct ProfileAddBody {
    #[serde(default)]
    name: String,
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    content: Option<String>,
}

async fn kernel_profile_add(
    State(state): State<Arc<AppState>>,
    Json(b): Json<ProfileAddBody>,
) -> Result<Json<KernelView>, ApiError> {
    let m = state.adapters.clone();
    blocking(move || crate::subs::add(&m, &b.name, b.url.as_deref(), b.content.as_deref())).await?;
    state.takeover.apply().await;
    Ok(Json(kernel_view(&state).await))
}

async fn kernel_profile_action(
    State(state): State<Arc<AppState>>,
    Path((id, action)): Path<(String, String)>,
) -> Result<Json<KernelView>, ApiError> {
    let m = state.adapters.clone();
    blocking(move || match action.as_str() {
        "update" => crate::subs::update(&m, &id).map(|_| ()),
        "activate" => crate::subs::activate(&m, &id),
        "delete" => crate::subs::remove(&m, &id),
        _ => Err(Coded::new(errcode::A_BAD_REQUEST, format!("未知操作 {action}")).into()),
    })
    .await?;
    state.takeover.apply().await;
    Ok(Json(kernel_view(&state).await))
}

// ---------------------------------------------------------- 代理面板 ----

/// Client for the bundled mihomo's controller, or VN-A611 when it is not running.
async fn panel(state: &AppState) -> Result<(crate::mihomo::Client, String), ApiError> {
    let config = state.kernel.running_config().await;
    let secret = state.adapters.config().kernel.secret;
    let c = crate::panel::client(&secret, config.is_some()).map_err(bad_request)?;
    Ok((c, config.unwrap_or_default()))
}

async fn panel_proxies(
    State(state): State<Arc<AppState>>,
) -> Result<Json<crate::panel::ProxiesView>, ApiError> {
    let (c, config) = panel(&state).await?;
    crate::panel::proxies(&c, &config)
        .await
        .map(Json)
        .map_err(bad_request)
}

#[derive(Deserialize)]
struct SelectBody {
    group: String,
    name: String,
}

async fn panel_select(
    State(state): State<Arc<AppState>>,
    Json(b): Json<SelectBody>,
) -> Result<StatusCode, ApiError> {
    let (c, _) = panel(&state).await?;
    crate::panel::select(&c, &b.group, &b.name)
        .await
        .map_err(bad_request)?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct DelayBody {
    /// One node, or…
    #[serde(default)]
    name: Option<String>,
    /// …every member of a group.
    #[serde(default)]
    group: Option<String>,
}

/// `{name: delay_ms}`; 0 = failed.
async fn panel_delay(
    State(state): State<Arc<AppState>>,
    Json(b): Json<DelayBody>,
) -> Result<Json<std::collections::HashMap<String, u32>>, ApiError> {
    let (c, _) = panel(&state).await?;
    let out = match (b.name, b.group) {
        (Some(n), _) => {
            let d = crate::panel::delay(&c, &n).await.map_err(bad_request)?;
            std::iter::once((n, d)).collect()
        }
        (None, Some(g)) => crate::panel::group_delay(&c, &g)
            .await
            .map_err(bad_request)?,
        _ => return Err(ApiError::bad(errcode::A_BAD_REQUEST, "需要 name 或 group")),
    };
    Ok(Json(out))
}

#[derive(Deserialize)]
struct ModeOnlyBody {
    mode: crate::profile::ProxyMode,
}

async fn panel_mode(
    State(state): State<Arc<AppState>>,
    Json(b): Json<ModeOnlyBody>,
) -> Result<StatusCode, ApiError> {
    state
        .takeover
        .set_kernel_mode(b.mode)
        .await
        .map_err(bad_request)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn panel_rules(
    State(state): State<Arc<AppState>>,
) -> Result<Json<Vec<crate::panel::Rule>>, ApiError> {
    let (c, _) = panel(&state).await?;
    crate::panel::rules(&c).await.map(Json).map_err(bad_request)
}

async fn panel_connections(
    State(state): State<Arc<AppState>>,
) -> Result<Json<crate::panel::ConnsView>, ApiError> {
    let (c, _) = panel(&state).await?;
    crate::panel::connections(&c)
        .await
        .map(Json)
        .map_err(bad_request)
}

#[derive(Deserialize)]
struct CloseBody {
    /// `None` closes every connection.
    #[serde(default)]
    id: Option<String>,
}

async fn panel_close(
    State(state): State<Arc<AppState>>,
    Json(b): Json<CloseBody>,
) -> Result<StatusCode, ApiError> {
    let (c, _) = panel(&state).await?;
    crate::panel::close(&c, b.id.as_deref())
        .await
        .map_err(bad_request)?;
    Ok(StatusCode::NO_CONTENT)
}

// ------------------------------------------ 订阅编辑与全局扩展 ----

async fn profile_outline(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Result<Json<crate::subs::Outline>, ApiError> {
    let m = state.adapters.clone();
    blocking(move || crate::subs::outline(&m, &id))
        .await
        .map(Json)
}

async fn profile_rules_put(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Json(b): Json<crate::enhance::RuleEdits>,
) -> Result<Json<crate::subs::Outline>, ApiError> {
    let m = state.adapters.clone();
    let id2 = id.clone();
    blocking(move || crate::subs::set_rules(&m, &id2, b)).await?;
    state.takeover.apply().await;
    let m = state.adapters.clone();
    blocking(move || crate::subs::outline(&m, &id))
        .await
        .map(Json)
}

#[derive(Serialize, Deserialize)]
struct ContentBody {
    content: String,
}

async fn profile_content_get(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Result<Json<ContentBody>, ApiError> {
    let m = state.adapters.clone();
    blocking(move || {
        crate::subs::outline(&m, &id)?; // existence check with the usual error
        Ok(ContentBody {
            content: crate::subs::read(&id)?,
        })
    })
    .await
    .map(Json)
}

async fn profile_content_put(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Json(b): Json<ContentBody>,
) -> Result<StatusCode, ApiError> {
    let m = state.adapters.clone();
    blocking(move || crate::subs::write_content(&m, &id, &b.content)).await?;
    state.takeover.apply().await;
    Ok(StatusCode::NO_CONTENT)
}

async fn extend_get() -> Result<Json<crate::enhance::Extension>, ApiError> {
    blocking(crate::enhance::load_extension).await.map(Json)
}

/// Saves the global extension after a dry run on the active subscription.
async fn extend_put(
    State(state): State<Arc<AppState>>,
    Json(ext): Json<crate::enhance::Extension>,
) -> Result<StatusCode, ApiError> {
    let m = state.adapters.clone();
    blocking(move || {
        let k = m.config().kernel;
        let raw = crate::subs::active_text(k.active.as_deref())?;
        let entry = k.profiles.iter().find(|p| k.active.as_ref() == Some(&p.id));
        let edits = entry.map(|e| e.rules.clone()).unwrap_or_default();
        let name = entry.map(|e| e.name.clone()).unwrap_or_default();
        crate::enhance::enhance(&raw, &edits, &ext, &name)
            .map_err(|e| Coded::new(errcode::A_EXTEND_INVALID, format!("{e:#}")))?;
        crate::enhance::save_extension(&ext)
    })
    .await?;
    state.takeover.apply().await;
    Ok(StatusCode::NO_CONTENT)
}

/// The config mihomo runs (or would run), with the controller secret masked.
async fn kernel_preview(State(state): State<Arc<AppState>>) -> Result<Json<ContentBody>, ApiError> {
    let cfg = state.adapters.config();
    let text = state
        .takeover
        .kernel_config(&cfg, !cfg.takeover)
        .map_err(|p| ApiError::bad(p.code, p.message))?;
    let secret = state.adapters.config().kernel.secret;
    let content = if secret.is_empty() {
        text
    } else {
        text.replace(&secret, "******")
    };
    Ok(Json(ContentBody { content }))
}

/// Graceful stop of a console-mode core (used by scripts/dev.ps1). The
/// service is stopped through the SCM instead.
async fn shutdown(State(state): State<Arc<AppState>>) -> Result<StatusCode, ApiError> {
    if state.mode != crate::runtime::Mode::Console {
        return Err(ApiError::bad(
            errcode::A_CONSOLE_ONLY,
            "服务模式请通过服务管理器停止",
        ));
    }
    state.stop.notify_one();
    Ok(StatusCode::ACCEPTED)
}

async fn takeover_preflight(State(state): State<Arc<AppState>>) -> Json<Preflight> {
    Json(state.takeover.preflight().await)
}

#[derive(Deserialize)]
struct ScriptQuery {
    #[serde(default)]
    dialer: bool,
}

/// Stand-alone link script for the current port / group names.
async fn clash_script_get(
    State(state): State<Arc<AppState>>,
    Query(q): Query<ScriptQuery>,
) -> String {
    let cfg = state.adapters.config();
    crate::clash_script::standalone(&crate::takeover::script_params(&cfg, q.dialer))
}

#[derive(Deserialize)]
struct EnableBody {
    enabled: bool,
}

async fn adapters_enable(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Json(body): Json<EnableBody>,
) -> Result<Json<ActionResult>, ApiError> {
    let st = state.clone();
    blocking(move || {
        let r = st.adapters.set_enabled(&id, body.enabled)?;
        st.refresh_outbounds_blocking()?;
        Ok(r)
    })
    .await
    .map(Json)
}

#[derive(Deserialize)]
struct ProbeBody {
    guid: String,
}

async fn adapters_probe(Json(body): Json<ProbeBody>) -> Result<Json<ProbeResult>, ApiError> {
    let (local, if_index) = blocking(move || {
        let list =
            discover::list().context(Coded::new(errcode::A_ENUM_ADAPTERS, "枚举网卡失败"))?;
        let a = list
            .iter()
            .find(|a| a.guid.eq_ignore_ascii_case(&body.guid))
            .ok_or_else(|| {
                Coded::new(
                    errcode::A_ADAPTER_NOT_FOUND,
                    format!("找不到网卡 {}", body.guid),
                )
            })?;
        let local = adapters::probe_address(a).ok_or_else(|| {
            Coded::new(
                errcode::A_NO_IPV4,
                format!("{} 没有可用的 IPv4 地址", a.name),
            )
        })?;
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
        .route("/api/v1/adapters/{id}/enable", post(adapters_enable))
        .route("/api/v1/takeover", get(takeover_get).put(takeover_put))
        .route("/api/v1/settings/port", put(port_put))
        .route("/api/v1/settings/clash", put(clash_put))
        .route("/api/v1/settings/mode", put(mode_put))
        .route("/api/v1/clash/test", post(clash_test))
        .route("/api/v1/clash/script", get(clash_script_get))
        .route("/api/v1/takeover/preflight", get(takeover_preflight))
        .route("/api/v1/shutdown", post(shutdown))
        .route("/api/v1/kernel", get(kernel_get))
        .route("/api/v1/kernel/settings", put(kernel_settings_put))
        .route("/api/v1/kernel/profiles", post(kernel_profile_add))
        .route("/api/v1/kernel/profiles/{id}/outline", get(profile_outline))
        .route("/api/v1/kernel/profiles/{id}/rules", put(profile_rules_put))
        .route(
            "/api/v1/kernel/profiles/{id}/content",
            get(profile_content_get).put(profile_content_put),
        )
        .route("/api/v1/kernel/extend", get(extend_get).put(extend_put))
        .route("/api/v1/kernel/preview", get(kernel_preview))
        .route(
            "/api/v1/kernel/profiles/{id}/{action}",
            post(kernel_profile_action),
        )
        .route("/api/v1/kernel/proxies", get(panel_proxies))
        .route("/api/v1/kernel/proxies/select", post(panel_select))
        .route("/api/v1/kernel/delay", post(panel_delay))
        .route("/api/v1/kernel/mode", put(panel_mode))
        .route("/api/v1/kernel/rules", get(panel_rules))
        .route("/api/v1/kernel/connections", get(panel_connections))
        .route("/api/v1/kernel/connections/close", post(panel_close))
        .route("/api/v1/vnic", get(vnic_get))
        .route("/api/v1/vnic/install", post(vnic_install))
        .route("/api/v1/vnic/uninstall", post(vnic_uninstall))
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
    let mut shutdown = state.shutdown.clone();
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
            // The only change ever sent is "shutting down".
            _ = shutdown.changed() => {
                let _ = socket.send(Message::Close(None)).await;
                break;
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

    #[test]
    fn error_codes_survive_context() {
        use anyhow::Context as _;
        // bail!(Coded) then outer context
        let e =
            (|| -> anyhow::Result<()> { anyhow::bail!(Coded::new(errcode::A_METRIC_RANGE, "x")) })(
            )
            .context("outer")
            .unwrap_err();
        assert_eq!(code_of(&e), Some(errcode::A_METRIC_RANGE));
        // Coded as context over a plain error, then another context
        let e = Err::<(), _>(std::io::Error::other("disk"))
            .context(Coded::new(errcode::A_CONFIG_IO, "save"))
            .context("outer")
            .unwrap_err();
        assert_eq!(code_of(&e), Some(errcode::A_CONFIG_IO));
        assert_eq!(
            bad_request(anyhow::anyhow!("plain")).1,
            errcode::A_BAD_REQUEST
        );
        assert_eq!(
            bad_request_as(errcode::A_PORT)(anyhow::anyhow!("plain")).1,
            errcode::A_PORT
        );
    }
}
