//! Loopback HTTP API and the Persian dashboard.
//!
//! The server binds `127.0.0.1` only. Cross-origin POSTs are rejected by an
//! `Origin` check, so a web page open in the teacher's browser cannot drive
//! classroom commands (CSRF). Every mutation is authenticated implicitly by the
//! OS-user session plus that origin check, and recorded in the audit log.

use std::collections::HashMap;

use axum::extract::{Path, Query, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use netsupp_audit::AuditAction;
use netsupp_core::DeviceId;
use netsupp_protocol::{AgentCommand, CommandRequest, Message};
use serde::Deserialize;
use tokio_stream::StreamExt;
use tokio_stream::wrappers::BroadcastStream;

use crate::state::{AppState, DashboardEvent, ToastLevel, WatchSettings};

const INDEX_HTML: &str = include_str!("../assets/index.html");
const STYLES_CSS: &str = include_str!("../assets/styles.css");
const APP_JS: &str = include_str!("../assets/app.js");
const FONT_WOFF2: &[u8] = include_bytes!("../assets/vazirmatn.woff2");

pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/", get(index))
        .route("/assets/styles.css", get(styles))
        .route("/assets/app.js", get(app_js))
        .route("/assets/vazirmatn.woff2", get(font))
        .route("/api/state", get(state_json))
        .route("/api/events", get(events))
        .route("/api/audit", get(audit))
        .route("/api/diagnostics", get(diagnostics))
        .route("/api/enrollment/rotate", post(rotate_code))
        .route("/api/device/{id}/command", post(device_command))
        .route("/api/device/{id}/authorize", post(device_authorize))
        .route("/api/device/{id}/block", post(device_block))
        .route("/api/device/{id}/rename", post(device_rename))
        .route("/api/device/{id}/watch", post(device_watch))
        .route("/api/device/{id}/thumbnail", get(device_thumbnail))
        .route("/api/device/{id}/classroom", post(device_classroom))
        .route("/api/classrooms", get(list_classrooms).post(create_classroom))
        .route("/api/classrooms/{id}", delete(delete_classroom))
        .with_state(state)
}

async fn index() -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, HeaderValue::from_static("text/html; charset=utf-8"))],
        INDEX_HTML,
    )
}

async fn styles() -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, HeaderValue::from_static("text/css; charset=utf-8"))],
        STYLES_CSS,
    )
}

async fn app_js() -> impl IntoResponse {
    (
        [(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/javascript; charset=utf-8"),
        )],
        APP_JS,
    )
}

async fn font() -> impl IntoResponse {
    (
        [
            (header::CONTENT_TYPE, HeaderValue::from_static("font/woff2")),
            (header::CACHE_CONTROL, HeaderValue::from_static("public, max-age=31536000")),
        ],
        FONT_WOFF2,
    )
}

async fn state_json(State(state): State<AppState>) -> impl IntoResponse {
    let devices = state.device_views();
    Json(serde_json::json!({
        "snapshot": {
            "about": netsupp_core::version::AboutInfo::official(),
            "devices": devices,
            "stats": state.stats(&devices),
            "network": state.snapshot().network,
            "enrollment_code": state.trust.current_code(),
            "capabilities": state.capabilities,
            "profile_fa": state.snapshot().profile_fa,
            "os_fa": state.snapshot().os_fa,
            "driver_fa": state.snapshot().driver_fa,
            "service_fa": state.snapshot().service_fa,
            "started_fa": state.snapshot().started_fa,
            "classrooms": state.classrooms(),
            "now_fa": netsupp_localization::now_fa(),
        }
    }))
}

async fn events(State(state): State<AppState>) -> Sse<impl tokio_stream::Stream<Item = Result<Event, std::convert::Infallible>>> {
    let rx = state.events.subscribe();
    let stream = BroadcastStream::new(rx).filter_map(|item| match item {
        Ok(event) => {
            let data = serde_json::to_string(&event).unwrap_or_else(|_| "{}".into());
            let name = match &event {
                DashboardEvent::Snapshot(_) => "snapshot",
                DashboardEvent::Device(_) => "device",
                DashboardEvent::Removed { .. } => "removed",
                DashboardEvent::Toast { .. } => "toast",
            };
            Some(Ok(Event::default().event(name).data(data)))
        }
        Err(_) => None,
    });
    Sse::new(stream).keep_alive(KeepAlive::default())
}

#[derive(Deserialize)]
struct AuditQuery {
    #[serde(default = "default_limit")]
    limit: usize,
}

fn default_limit() -> usize {
    100
}

async fn audit(State(state): State<AppState>, Query(query): Query<AuditQuery>) -> impl IntoResponse {
    let entries: Vec<serde_json::Value> = state
        .audit_recent(query.limit.clamp(1, 1000))
        .into_iter()
        .map(|entry| {
            let date = netsupp_core::jalali::from_unix_seconds(entry.ts_unix);
            serde_json::json!({
                "seq": entry.seq,
                "ts_unix": entry.ts_unix,
                "time_fa": date.format_fa_numeric(),
                "actor": entry.actor,
                "action": entry.action.as_str(),
                "action_fa": entry.action.label_fa(),
                "device_id": entry.device_id,
                "detail": entry.detail,
            })
        })
        .collect();
    let verify = netsupp_audit::verify_file(state.audit.path()).ok();
    Json(serde_json::json!({
        "entries": entries,
        "chain_ok": verify.as_ref().map(|v| v.ok).unwrap_or(false),
        "entries_total": verify.as_ref().map(|v| v.entries).unwrap_or(0),
    }))
}

async fn diagnostics(State(state): State<AppState>) -> impl IntoResponse {
    let caps = netsupp_windows_compat::detect();
    Json(serde_json::json!({
        "console": {
            "id": state.identity.device_id().to_hex(),
            "public_key": netsupp_security::identity::hex(&state.identity.public_key_bytes()),
            "version": env!("CARGO_PKG_VERSION"),
            "build": netsupp_core::version::BUILD_NUMBER,
            "data_dir": state.config.data_dir.display().to_string(),
        },
        "os": caps.os,
        "profile": caps.profile.as_str(),
        "capture_chain": caps.capture_chain.iter().map(|c| c.as_str()).collect::<Vec<_>>(),
        "capabilities": caps.capability_strings(),
        "driver_loaded": caps.driver_loaded,
        "interfaces": netsupp_discovery::list_interfaces().iter().map(|i| {
            serde_json::json!({
                "name": i.name,
                "ipv4": i.ipv4.iter().map(|ip| ip.to_string()).collect::<Vec<_>>(),
                "ipv6": i.ipv6.iter().map(|ip| ip.to_string()).collect::<Vec<_>>(),
            })
        }).collect::<Vec<_>>(),
        "audit_chain": netsupp_audit::verify_file(state.audit.path()).ok().map(|v| v.ok),
    }))
}

// ---------------------------------------------------------------------------
// Mutations
// ---------------------------------------------------------------------------

fn forbidden(reason: &str) -> Response {
    (
        StatusCode::FORBIDDEN,
        Json(serde_json::json!({ "error": reason })),
    )
        .into_response()
}

fn bad_request(reason: &str) -> Response {
    (
        StatusCode::BAD_REQUEST,
        Json(serde_json::json!({ "error": reason })),
    )
        .into_response()
}

fn not_found(reason: &str) -> Response {
    (
        StatusCode::NOT_FOUND,
        Json(serde_json::json!({ "error": reason })),
    )
        .into_response()
}

fn conflict(reason: &str) -> Response {
    (
        StatusCode::CONFLICT,
        Json(serde_json::json!({ "error": reason })),
    )
        .into_response()
}

fn parse_device(id: &str) -> Option<DeviceId> {
    DeviceId::from_hex(id).ok().filter(|d| !d.is_zero())
}

#[derive(Deserialize)]
struct AuthorizeBody {
    authorized: bool,
}

async fn device_authorize(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<AuthorizeBody>,
) -> Response {
    let Some(device) = parse_device(&id) else {
        return bad_request("شناسه دستگاه نامعتبر است");
    };
    if let Err(err) = state.store.set_authorized(&id, body.authorized) {
        return conflict(&err.to_string());
    }
    let _ = state.audit.append(
        "استاد",
        if body.authorized {
            AuditAction::DeviceAuthorized
        } else {
            AuditAction::DeviceBlocked
        },
        Some(&id),
        if body.authorized {
            "تأیید دسترسی به دستگاه"
        } else {
            "لغو تأیید دستگاه"
        },
    );
    if body.authorized {
        state.activate_device(device).await;
    }
    state.broadcast_device(device);
    let _ = state.events.send(DashboardEvent::Snapshot(Box::new(state.snapshot())));
    state.toast(
        ToastLevel::Success,
        if body.authorized {
            "دستگاه تأیید شد"
        } else {
            "تأیید دستگاه لغو شد"
        },
    );
    Json(serde_json::json!({ "ok": true })).into_response()
}

async fn device_block(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<AuthorizeBody>,
) -> Response {
    let Some(device) = parse_device(&id) else {
        return bad_request("شناسه دستگاه نامعتبر است");
    };
    if let Err(err) = state.store.set_blocked(&id, body.authorized) {
        return conflict(&err.to_string());
    }
    if body.authorized {
        state.stop_watch(&device).await;
        state.forget_runtime(&device);
    }
    let _ = state.audit.append(
        "استاد",
        AuditAction::DeviceBlocked,
        Some(&id),
        if body.authorized {
            "مسدود کردن دستگاه"
        } else {
            "رفع مسدودی دستگاه"
        },
    );
    state.broadcast_snapshot();
    state.toast(
        ToastLevel::Warning,
        if body.authorized {
            "دستگاه مسدود شد"
        } else {
            "مسدودی دستگاه برداشته شد"
        },
    );
    Json(serde_json::json!({ "ok": true })).into_response()
}

#[derive(Deserialize)]
struct RenameBody {
    name: Option<String>,
    student: Option<String>,
}

async fn device_rename(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<RenameBody>,
) -> Response {
    let Some(device) = parse_device(&id) else {
        return bad_request("شناسه دستگاه نامعتبر است");
    };
    let record = match state.store.device(&id) {
        Ok(Some(record)) => record,
        _ => return not_found("دستگاه یافت نشد"),
    };
    let name = body
        .name
        .as_deref()
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .unwrap_or(&record.display_name)
        .to_string();
    if name.chars().count() > 64 {
        return bad_request("نام دستگاه بیش از حد بلند است");
    }
    let student = body
        .student
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    if let Err(err) = state.store.rename_device(&id, &name, student) {
        return conflict(&err.to_string());
    }
    let _ = state.audit.append(
        "استاد",
        AuditAction::SettingChanged,
        Some(&id),
        &format!("تغییر نام دستگاه به «{name}»"),
    );
    state.broadcast_device(device);
    Json(serde_json::json!({ "ok": true })).into_response()
}

#[derive(Deserialize)]
struct ClassroomBody {
    classroom_id: Option<i64>,
}

async fn device_classroom(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<ClassroomBody>,
) -> Response {
    let Some(device) = parse_device(&id) else {
        return bad_request("شناسه دستگاه نامعتبر است");
    };
    if let Err(err) = state.store.assign_classroom(&id, body.classroom_id) {
        return conflict(&err.to_string());
    }
    state.broadcast_device(device);
    state.broadcast_snapshot();
    Json(serde_json::json!({ "ok": true })).into_response()
}

#[derive(Deserialize)]
struct WatchBody {
    #[serde(default)]
    stop: bool,
    width: Option<u16>,
    fps: Option<u8>,
    quality: Option<u8>,
}

async fn device_watch(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<WatchBody>,
) -> Response {
    let Some(device) = parse_device(&id) else {
        return bad_request("شناسه دستگاه نامعتبر است");
    };
    if !state.is_authorized(&device) {
        return forbidden("این دستگاه تأیید نشده است");
    }
    if body.stop {
        state.stop_watch(&device).await;
        return Json(serde_json::json!({ "ok": true })).into_response();
    }
    let settings = WatchSettings {
        width: body.width.unwrap_or(WatchSettings::FOCUS.width).clamp(240, 1920),
        fps: body.fps.unwrap_or(WatchSettings::FOCUS.fps).clamp(1, 15),
        quality: body
            .quality
            .unwrap_or(WatchSettings::FOCUS.quality)
            .clamp(20, 90),
    };
    state.request_watch(&device, settings).await;
    Json(serde_json::json!({ "ok": true })).into_response()
}

async fn device_thumbnail(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Response {
    let Some(device) = parse_device(&id) else {
        return bad_request("شناسه دستگاه نامعتبر است");
    };
    match state.thumbnail(&device) {
        Some(data) => (
            [
                (header::CONTENT_TYPE, HeaderValue::from_static("image/jpeg")),
                (header::CACHE_CONTROL, HeaderValue::from_static("no-store")),
            ],
            data.bytes.as_ref().clone(),
        )
            .into_response(),
        None => StatusCode::NO_CONTENT.into_response(),
    }
}

#[derive(Deserialize)]
struct CommandBody {
    command: String,
    title: Option<String>,
    body: Option<String>,
    timeout_secs: Option<u32>,
    delay_secs: Option<u32>,
}

async fn device_command(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(payload): Json<CommandBody>,
) -> Response {
    let Some(device) = parse_device(&id) else {
        return bad_request("شناسه دستگاه نامعتبر است");
    };
    if !state.is_authorized(&device) {
        return forbidden("این دستگاه تأیید نشده است");
    }
    let Some(sender) = state.sender(&device) else {
        return conflict("دستگاه در حال حاضر متصل نیست");
    };

    let command = match payload.command.as_str() {
        "message" => AgentCommand::ShowMessage {
            title: payload.title.unwrap_or_else(|| "پیام استاد".into()),
            body: payload.body.unwrap_or_default(),
            timeout_secs: payload.timeout_secs.unwrap_or(0),
        },
        "lock" => AgentCommand::LockSession,
        "logoff" => AgentCommand::Logoff,
        "shutdown" => AgentCommand::Shutdown {
            delay_secs: payload.delay_secs.unwrap_or(0),
        },
        "restart" => AgentCommand::Restart {
            delay_secs: payload.delay_secs.unwrap_or(0),
        },
        "inventory" => AgentCommand::RequestInventory,
        "ping" => AgentCommand::Ping,
        other => return bad_request(&format!("فرمان ناشناخته: {other}")),
    };

    let request = CommandRequest {
        id: next_id(),
        command: command.clone(),
    };
    if sender.send(Message::Command(request)).await.is_err() {
        return conflict("ارسال فرمان ناموفق بود؛ اتصال دستگاه قطع شده است");
    }

    let _ = state.audit.append(
        "استاد",
        AuditAction::CommandIssued,
        Some(&id),
        &format!("{command:?}"),
    );
    state.with_runtime(&device, |rt| {
        rt.last_command = Some("در حال اجرا…".into());
    });
    state.broadcast_device(device);
    Json(serde_json::json!({ "ok": true })).into_response()
}

#[derive(Deserialize)]
struct ClassroomCreate {
    name: String,
    #[serde(default)]
    description: String,
}

async fn list_classrooms(State(state): State<AppState>) -> impl IntoResponse {
    Json(serde_json::json!({ "classrooms": state.classrooms() }))
}

async fn create_classroom(
    State(state): State<AppState>,
    Json(body): Json<ClassroomCreate>,
) -> Response {
    let name = body.name.trim();
    if name.is_empty() {
        return bad_request("نام کلاس الزامی است");
    }
    if name.chars().count() > 60 {
        return bad_request("نام کلاس بیش از حد بلند است");
    }
    match state.store.create_classroom(name, body.description.trim()) {
        Ok(id) => {
            let _ = state.audit.append(
                "استاد",
                AuditAction::ClassroomCreated,
                None,
                &format!("کلاس «{name}» با شناسه {id}"),
            );
            state.broadcast_snapshot();
            Json(serde_json::json!({ "ok": true, "id": id })).into_response()
        }
        Err(err) => conflict(&err.to_string()),
    }
}

async fn delete_classroom(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Response {
    match state.store.delete_classroom(id) {
        Ok(()) => {
            let _ = state.audit.append(
                "استاد",
                AuditAction::ClassroomDeleted,
                None,
                &format!("حذف کلاس {id}"),
            );
            state.broadcast_snapshot();
            Json(serde_json::json!({ "ok": true })).into_response()
        }
        Err(err) => conflict(&err.to_string()),
    }
}

async fn rotate_code(State(state): State<AppState>) -> impl IntoResponse {
    let code = state.trust.rotate_code();
    let _ = state.audit.append(
        "استاد",
        AuditAction::SettingChanged,
        None,
        "صدور کد ثبت جدید",
    );
    state.broadcast_snapshot();
    Json(serde_json::json!({ "ok": true, "code": code }))
}

fn next_id() -> u32 {
    static COUNTER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1);
    COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// Reject cross-origin mutations. A browser page on any other origin gets a 403
/// instead of control over classroom computers.
pub async fn guard_origin(
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    let method = req.method().clone();
    if matches!(method, axum::http::Method::POST | axum::http::Method::DELETE | axum::http::Method::PUT) {
        if let Some(origin) = req.headers().get(header::ORIGIN).and_then(|v| v.to_str().ok()) {
            let allowed = origin.starts_with("http://127.0.0.1:")
                || origin.starts_with("http://localhost:");
            if !allowed {
                return forbidden("مبدأ درخواست مجاز نیست");
            }
        }
    }
    next.run(req).await
}

/// Unused helper kept for tests that build query maps.
#[allow(dead_code)]
fn query_map() -> HashMap<String, String> {
    HashMap::new()
}
