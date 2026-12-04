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
use netsupp_protocol::{
    AgentCommand, CommandRequest, ControlMode, InputBatch, InputEvent, InteractiveKind, Message,
};
use serde::Deserialize;
use tokio_stream::StreamExt;
use tokio_stream::wrappers::BroadcastStream;

use crate::state::{
    AppState, BroadcastSettings, DashboardEvent, SessionMode, ToastLevel, WatchSettings,
};

const INDEX_HTML: &str = include_str!("../assets/index.html");
const STYLES_CSS: &str = include_str!("../assets/styles.css");
const APP_JS: &str = include_str!("../assets/app.js");
const LOGO_PNG: &[u8] = include_bytes!("../assets/logo.png");
// The console is Persian: the bundled Vazirmatn carries the Arabic-script
// shaping (letter joins, ZWNJ, diacritics), so the page never depends on a
// Persian font being installed on the teacher's computer.
const FONT_REGULAR: &[u8] = include_bytes!("../assets/fonts/Vazirmatn-Regular.woff2");
const FONT_MEDIUM: &[u8] = include_bytes!("../assets/fonts/Vazirmatn-Medium.woff2");
const FONT_BOLD: &[u8] = include_bytes!("../assets/fonts/Vazirmatn-Bold.woff2");

pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/", get(index))
        .route("/assets/styles.css", get(styles))
        .route("/assets/app.js", get(app_js))
        .route("/assets/logo.png", get(logo))
        .route("/assets/fonts/Vazirmatn-Regular.woff2", get(font_regular))
        .route("/assets/fonts/Vazirmatn-Medium.woff2", get(font_medium))
        .route("/assets/fonts/Vazirmatn-Bold.woff2", get(font_bold))
        .route("/api/state", get(state_json))
        .route("/api/events", get(events))
        .route("/api/audit", get(audit))
        .route("/api/diagnostics", get(diagnostics))
        .route("/api/enrollment/rotate", post(rotate_code))
        .route("/api/broadcast", post(set_broadcast))
        .route("/api/device/{id}/command", post(device_command))
        .route("/api/group/command", post(group_command))
        .route("/api/attendance.csv", get(attendance_csv))
        .route("/api/snapshot", post(class_snapshot))
        .route("/api/share", get(list_shared_files))
        .route("/api/device/{id}/share", post(send_shared_file))
        .route("/api/group/share", post(group_shared_file))
        .route("/api/assignments", get(list_assignments))
        .route("/api/assignments.zip", get(assignments_zip))
        .route("/api/assignment/start", post(assignment_start))
        .route("/api/assignment/close", post(assignment_close))
        .route("/api/lesson/start", post(lesson_start))
        .route("/api/lesson/close", post(lesson_close))
        .route("/api/lesson/report.html", get(lesson_report_html))
        .route("/api/lesson/report.csv", get(lesson_report_csv))
        .route("/api/readiness", get(readiness_json))
        .route("/api/readiness/refresh", post(readiness_refresh))
        .route("/api/policy", get(policy_view).post(policy_set))
        .route("/api/interactive", post(interactive_start))
        .route("/api/interactive/close", post(interactive_close))
        .route("/api/hands/clear", post(clear_hands))
        .route("/api/ticker", post(set_ticker))
        .route("/api/session/mode", post(session_mode))
        .route("/api/session/timer", post(session_timer))
        .route("/api/device/{id}/authorize", post(device_authorize))
        .route("/api/device/{id}/block", post(device_block))
        .route("/api/device/{id}/rename", post(device_rename))
        .route("/api/device/{id}/watch", post(device_watch))
        .route("/api/device/{id}/thumbnail", get(device_thumbnail))
        .route(
            "/api/device/{id}/control",
            get(device_control_state).post(device_control),
        )
        .route("/api/device/{id}/input", post(device_input))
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

async fn logo() -> impl IntoResponse {
    (
        [
            (header::CONTENT_TYPE, HeaderValue::from_static("image/png")),
            (header::CACHE_CONTROL, HeaderValue::from_static("public, max-age=31536000")),
        ],
        LOGO_PNG,
    )
}

fn woff2(bytes: &'static [u8]) -> impl IntoResponse {
    (
        [
            (header::CONTENT_TYPE, HeaderValue::from_static("font/woff2")),
            (
                header::CACHE_CONTROL,
                HeaderValue::from_static("public, max-age=31536000, immutable"),
            ),
        ],
        bytes,
    )
}

async fn font_regular() -> impl IntoResponse {
    woff2(FONT_REGULAR)
}

async fn font_medium() -> impl IntoResponse {
    woff2(FONT_MEDIUM)
}

async fn font_bold() -> impl IntoResponse {
    woff2(FONT_BOLD)
}

async fn state_json(State(state): State<AppState>) -> impl IntoResponse {
    // One snapshot per request: the old version built six of them (each hitting
    // SQLite) just to fill one JSON object.
    Json(serde_json::json!({ "snapshot": state.snapshot() }))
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
        return bad_request("شناسهٔ دستگاه نامعتبر است");
    };
    if let Err(err) = state.store.set_authorized(&id, body.authorized) {
        return conflict(&err.to_string());
    }
    let _ = state.audit.append(
        "Teacher",
        if body.authorized {
            AuditAction::DeviceAuthorized
        } else {
            AuditAction::DeviceBlocked
        },
        Some(&id),
        if body.authorized {
            "دسترسی دستگاه تأیید شد"
        } else {
            "تأیید دستگاه لغو شد"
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
        return bad_request("شناسهٔ دستگاه نامعتبر است");
    };
    if let Err(err) = state.store.set_blocked(&id, body.authorized) {
        return conflict(&err.to_string());
    }
    if body.authorized {
        state.stop_watch(&device).await;
        state.forget_runtime(&device);
    }
    let _ = state.audit.append(
        "Teacher",
        AuditAction::DeviceBlocked,
        Some(&id),
        if body.authorized {
            "دستگاه مسدود شد"
        } else {
            "مسدودی دستگاه برداشته شد"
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
        return bad_request("شناسهٔ دستگاه نامعتبر است");
    };
    let record = match state.store.device(&id) {
        Ok(Some(record)) => record,
        _ => return not_found("دستگاه پیدا نشد"),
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
        "Teacher",
        AuditAction::SettingChanged,
        Some(&id),
        &format!("نام دستگاه به «{name}» تغییر کرد"),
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
        return bad_request("شناسهٔ دستگاه نامعتبر است");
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
        return bad_request("شناسهٔ دستگاه نامعتبر است");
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

/// Take a fresh frame from every connected device and write the folder.
///
/// Synchronous on purpose: the caller gets the report, the folder path and how
/// many devices did not answer, instead of an acknowledgement and a hope.
async fn class_snapshot(State(state): State<AppState>) -> Response {
    match crate::snapshot::capture_class(&state).await {
        Ok(report) => Json(report).into_response(),
        Err(message) => bad_request(&message),
    }
}

async fn device_thumbnail(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Response {
    let Some(device) = parse_device(&id) else {
        return bad_request("شناسهٔ دستگاه نامعتبر است");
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

async fn list_shared_files(State(state): State<AppState>) -> impl IntoResponse {
    Json(serde_json::json!({
        "dir": state.share_dir.display().to_string(),
        "files": state.share_files(),
    }))
}

async fn list_assignments(State(state): State<AppState>) -> impl IntoResponse {
    Json(serde_json::json!({
        "dir": state.received_dir.display().to_string(),
        "files": state.collected_files(),
    }))
}

/// Everything the class sent back in one archive, grouped per device.
///
/// The bundles are already ZIP files; nesting them keeps the student folder
/// visible when the teacher unpacks the class archive with Explorer.
async fn assignments_zip(State(state): State<AppState>) -> Response {
    let mut entries: Vec<(String, Vec<u8>)> = Vec::new();
    for file in state.collected_files() {
        let path = state.received_dir.join(&file.device).join(&file.name);
        let Ok(bytes) = tokio::fs::read(&path).await else {
            continue;
        };
        let device: String = file.device.chars().take(8).collect();
        entries.push((format!("{device}/{}", file.name), bytes));
    }
    let zip = netsupp_core::zip::zip_store(&entries);
    (
        [(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/zip"),
        )],
        zip,
    )
        .into_response()
}

fn default_true() -> bool {
    true
}

#[derive(Deserialize)]
struct ShareBody {
    name: String,
    /// Queue the delivery when the device is offline (default).
    #[serde(default = "default_true")]
    queue: bool,
}

async fn send_shared_file(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<ShareBody>,
) -> Response {
    let Some(device) = parse_device(&id) else {
        return bad_request("شناسهٔ دستگاه نامعتبر است");
    };
    if !state.is_authorized(&device) {
        return forbidden("این دستگاه تأیید نشده است");
    }
    let name = body.name.trim();
    if state.sender(&device).is_none() {
        if body.queue {
            return match state.queue_delivery(device, name) {
                Ok(id) => Json(serde_json::json!({ "ok": true, "id": id, "queued": true }))
                    .into_response(),
                Err(err) => conflict(&err),
            };
        }
        return conflict("دستگاه متصل نیست");
    }
    match state.start_file_transfer(device, name) {
        Ok(transfer_id) => {
            Json(serde_json::json!({ "ok": true, "id": transfer_id })).into_response()
        }
        Err(err) => conflict(&err),
    }
}

#[derive(Deserialize)]
struct GroupShareBody {
    name: String,
    /// Devices chosen in the table; empty means every authorised device.
    #[serde(default)]
    ids: Vec<String>,
}

async fn group_shared_file(
    State(state): State<AppState>,
    Json(body): Json<GroupShareBody>,
) -> Response {
    let name = body.name.trim();
    let targets: Vec<DeviceId> = if body.ids.is_empty() {
        state
            .device_views()
            .iter()
            .filter(|device| device.authorized && !device.blocked)
            .filter_map(|device| parse_device(&device.id))
            .collect()
    } else {
        let mut seen = std::collections::HashSet::new();
        body.ids
            .iter()
            .filter_map(|id| parse_device(id))
            .filter(|device| seen.insert(*device))
            .collect()
    };
    let mut sent = 0u32;
    let mut queued = 0u32;
    let mut failed = 0u32;
    for device in targets {
        if !state.is_authorized(&device) {
            failed += 1;
            continue;
        }
        let result = if state.sender(&device).is_some() {
            state.start_file_transfer(device, name).map(|_| false)
        } else {
            state.queue_delivery(device, name).map(|_| true)
        };
        match result {
            Ok(true) => queued += 1,
            Ok(false) => sent += 1,
            Err(_) => failed += 1,
        }
    }
    Json(serde_json::json!({
        "ok": failed == 0,
        "sent": sent,
        "queued": queued,
        "failed": failed,
    }))
    .into_response()
}

#[derive(Deserialize)]
struct InteractionBody {
    kind: String,
    #[serde(default)]
    prompt: String,
    #[serde(default)]
    options: Vec<String>,
    #[serde(default)]
    anonymous: bool,
    #[serde(default)]
    correct: Option<u8>,
}

async fn interactive_start(
    State(state): State<AppState>,
    Json(body): Json<InteractionBody>,
) -> Response {
    let kind = match body.kind.as_str() {
        "hand" => InteractiveKind::Hand,
        "understood" => InteractiveKind::Understood,
        "poll" => InteractiveKind::Poll,
        "quiz" => InteractiveKind::Quiz,
        other => return bad_request(&format!("نوع تعامل ناشناخته است: {other}")),
    };
    let prompt = if body.prompt.trim().is_empty() {
        match kind {
            InteractiveKind::Hand => "Raise your hand".to_string(),
            InteractiveKind::Understood => "Did you follow that?".to_string(),
            InteractiveKind::Poll => "What do you think?".to_string(),
            InteractiveKind::Quiz => "Which answer is correct?".to_string(),
        }
    } else {
        body.prompt
    };
    match state
        .start_interaction(kind, &prompt, body.options, body.anonymous, body.correct)
        .await
    {
        Ok(id) => Json(serde_json::json!({ "ok": true, "id": id })).into_response(),
        Err(err) => conflict(&err),
    }
}

async fn interactive_close(State(state): State<AppState>) -> Response {
    match state.close_interaction().await {
        Ok(Some(id)) => Json(serde_json::json!({ "ok": true, "id": id })).into_response(),
        Ok(None) => conflict("آن تعامل دیگر در جریان نیست"),
        Err(err) => conflict(&err),
    }
}

#[derive(Deserialize)]
struct TickerBody {
    #[serde(default)]
    text: String,
}

async fn set_ticker(State(state): State<AppState>, Json(body): Json<TickerBody>) -> Response {
    let ticker = state.set_ticker(&body.text).await;
    Json(serde_json::json!({ "ok": true, "ticker": ticker })).into_response()
}

async fn clear_hands(State(state): State<AppState>) -> Response {
    state.clear_hands();
    Json(serde_json::json!({ "ok": true })).into_response()
}

#[derive(Deserialize)]
struct ControlBody {
    active: bool,
    #[serde(default)]
    mode: Option<String>,
    /// Test-only: run the session without injecting on the agent.
    #[serde(default)]
    dry_run: bool,
}

async fn device_control_state(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Response {
    let Some(device) = parse_device(&id) else {
        return bad_request("شناسهٔ دستگاه نامعتبر است");
    };
    Json(state.control_view(&device)).into_response()
}

async fn device_control(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<ControlBody>,
) -> Response {
    let Some(device) = parse_device(&id) else {
        return bad_request("شناسهٔ دستگاه نامعتبر است");
    };
    if !state.is_authorized(&device) {
        return forbidden("این دستگاه تأیید نشده است");
    }
    if !body.active {
        return match state.stop_control(&device, "teacher request").await {
            Ok(view) => Json(view).into_response(),
            Err(err) => conflict(&err),
        };
    }
    let mode = match body.mode.as_deref().unwrap_or("full") {
        "view" => ControlMode::View,
        "shared" => ControlMode::Shared,
        "full" => ControlMode::Full,
        other => return bad_request(&format!("حالت کنترل ناشناخته است: {other}")),
    };
    match state.start_control(device, mode, body.dry_run).await {
        Ok(view) => Json(view).into_response(),
        Err(err) => conflict(&err),
    }
}

#[derive(Deserialize)]
struct InputBody {
    seq: u64,
    #[serde(default)]
    sent_ms: u64,
    events: Vec<InputEvent>,
}

async fn device_input(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<InputBody>,
) -> Response {
    let Some(device) = parse_device(&id) else {
        return bad_request("شناسهٔ دستگاه نامعتبر است");
    };
    if body.events.is_empty() {
        return Json(serde_json::json!({ "ok": true })).into_response();
    }
    // Bound the work an accidental (or hostile) page can cause per request.
    if body.events.len() > 128 {
        return bad_request("دستهٔ ورودی بیش از حد بزرگ است");
    }
    let batch = InputBatch {
        seq: body.seq,
        sent_ms: if body.sent_ms == 0 {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as u64)
                .unwrap_or(0)
        } else {
            body.sent_ms
        },
        events: body.events,
    };
    match state.forward_input(&device, batch).await {
        Ok(()) => Json(serde_json::json!({ "ok": true })).into_response(),
        Err(err) => conflict(&err),
    }
}

#[derive(Deserialize)]
struct BroadcastBody {
    active: bool,
    width: Option<u16>,
    fps: Option<u8>,
    quality: Option<u8>,
}

async fn set_broadcast(
    State(state): State<AppState>,
    Json(body): Json<BroadcastBody>,
) -> Response {
    let fallback = BroadcastSettings::DEFAULT;
    let settings = BroadcastSettings {
        width: body.width.unwrap_or(fallback.width),
        fps: body.fps.unwrap_or(fallback.fps),
        quality: body.quality.unwrap_or(fallback.quality),
    }
    .clamped();
    state.set_broadcast(body.active, Some(settings));
    let _ = state.audit.append(
        "Teacher",
        if body.active {
            AuditAction::BroadcastStarted
        } else {
            AuditAction::BroadcastStopped
        },
        None,
        &format!(
            "{}×{} پیکسل، {} فریم بر ثانیه، کیفیت {}",
            settings.width, settings.width, settings.fps, settings.quality
        ),
    );
    Json(state.broadcast_view()).into_response()
}

#[derive(Deserialize)]
struct SessionModeBody {
    mode: String,
}

async fn session_mode(State(state): State<AppState>, Json(body): Json<SessionModeBody>) -> Response {
    let Some(mode) = SessionMode::parse(&body.mode) else {
        return bad_request("حالت جلسه نامعتبر است (آزاد/تمرین/آزمون/ارائه)");
    };
    Json(state.set_session_mode(mode)).into_response()
}

#[derive(Deserialize)]
struct SessionTimerBody {
    #[serde(default)]
    duration_secs: u32,
}

async fn session_timer(
    State(state): State<AppState>,
    Json(body): Json<SessionTimerBody>,
) -> Response {
    Json(state.set_session_timer(body.duration_secs)).into_response()
}

#[derive(Deserialize)]
struct CommandBody {
    command: String,
    title: Option<String>,
    body: Option<String>,
    timeout_secs: Option<u32>,
    delay_secs: Option<u32>,
    /// Assignment folder on the student's computer (`collect`).
    folder: Option<String>,
}

async fn device_command(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(payload): Json<CommandBody>,
) -> Response {
    let Some(device) = parse_device(&id) else {
        return bad_request("شناسهٔ دستگاه نامعتبر است");
    };
    if !state.is_authorized(&device) {
        return forbidden("این دستگاه تأیید نشده است");
    }
    let Some(sender) = state.sender(&device) else {
        return conflict("دستگاه متصل نیست");
    };

    let command = match payload.command.as_str() {
        value => match build_command(value, &payload) {
            Ok(command) => command,
            Err(message) => return bad_request(&message),
        },
    };

    let request = CommandRequest {
        id: next_id(),
        command: command.clone(),
    };
    if sender.send(Message::Command(request)).await.is_err() {
        return conflict("ارسال فرمان ممکن نشد؛ دستگاه قطع شد");
    }

    let _ = state.audit.append(
        "Teacher",
        AuditAction::CommandIssued,
        Some(&id),
        &format!("{}", command_label_fa(&payload.command)),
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
        return bad_request("نام کلاس لازم است");
    }
    if name.chars().count() > 60 {
        return bad_request("نام کلاس بیش از حد بلند است");
    }
    match state.store.create_classroom(name, body.description.trim()) {
        Ok(id) => {
            let _ = state.audit.append(
                "Teacher",
                AuditAction::ClassroomCreated,
                None,
                &format!("کلاس «{name}» با کد {id}"),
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
                "Teacher",
                AuditAction::ClassroomDeleted,
                None,
                &format!("کلاس {id} حذف شد"),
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
        "Teacher",
        AuditAction::SettingChanged,
        None,
        "کد تازهٔ کلاس صادر شد",
    );
    state.broadcast_snapshot();
    Json(serde_json::json!({ "ok": true, "code": code }))
}

/// The Persian name of a console command, for the audit line a teacher reads.
fn command_label_fa(name: &str) -> &str {
    match name {
        "message" => "نمایش پیام",
        "overlay" => "قفل کلاس",
        "overlay_off" => "برداشتن پوشش",
        "mute" => "بی‌صدا کردن",
        "unmute" => "باصدا کردن",
        "lock" => "قفل ویندوز",
        "logoff" => "خروج از حساب",
        "shutdown" => "خاموش‌کردن",
        "restart" => "راه‌اندازی مجدد",
        "inventory" => "فهرست سخت‌افزار",
        "ping" => "بررسی اتصال",
        other => other,
    }
}

fn next_id() -> u32 {
    static COUNTER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1);
    COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// One place that translates the UI's command names into protocol commands, so
/// the single-device and group endpoints can never drift apart.
#[derive(Deserialize)]
struct AssignmentStartBody {
    title: Option<String>,
    /// Free text from the dashboard, checked before it reaches the wire.
    language: Option<String>,
    seconds: Option<u32>,
}

/// Send one command to every authorised, connected device. Used by the
/// assignment timer, whose command is built once and carries the run id.
async fn send_to_class(state: &AppState, command: AgentCommand) -> (usize, usize) {
    let targets: Vec<DeviceId> = state
        .device_views()
        .into_iter()
        .filter(|device| device.authorized && device.connected)
        .filter_map(|device| DeviceId::from_hex(&device.id).ok())
        .collect();
    let mut sent = 0usize;
    let mut failed = 0usize;
    for device in &targets {
        let Some(sender) = state.sender(device) else {
            failed += 1;
            continue;
        };
        let request = CommandRequest {
            id: next_id(),
            command: command.clone(),
        };
        if sender.send(Message::Command(request)).await.is_ok() {
            sent += 1;
        } else {
            failed += 1;
        }
    }
    (sent, failed)
}

async fn assignment_start(
    State(state): State<AppState>,
    Json(payload): Json<AssignmentStartBody>,
) -> Response {
    let title = payload.title.unwrap_or_default();
    let asked = payload.language.unwrap_or_else(|| "other".into());
    // The language is shown on every device's tray menu, so keep it to the ids the
    // roadmap lists and fall back to `other` for anything unexpected.
    let language = if !asked.is_empty()
        && asked.len() <= 24
        && asked
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "+#.-_".contains(c))
    {
        asked
    } else {
        "other".to_string()
    };
    let seconds = payload.seconds.unwrap_or(1800);
    let run = match state.start_assignment(&title, &language, seconds) {
        Ok(run) => run,
        Err(message) => return bad_request(&message),
    };
    let command = AgentCommand::AssignmentStart {
        run: run as u64,
        title: title.trim().to_string(),
        language,
        seconds,
    };
    let (sent, failed) = send_to_class(&state, command).await;
    Json(serde_json::json!({
        "ok": true,
        "run": run,
        "seconds": seconds,
        "sent": sent,
        "failed": failed
    }))
    .into_response()
}

async fn policy_view(State(state): State<AppState>) -> Response {
    Json(serde_json::json!({
        "mode": state.policy_mode(),
        "mode_fa": state.policy_mode_fa(),
        "banned": state.process_policy()
    }))
    .into_response()
}

#[derive(Deserialize)]
struct PolicyBody {
    /// `deny` when the caller predates modes; the console decides otherwise.
    #[serde(default)]
    mode: String,
    #[serde(default)]
    banned: Vec<String>,
}

/// Save the class's policy (mode and list) and push it to every connected agent.
/// The list comes back normalised, which is what the agent will enforce.
async fn policy_set(State(state): State<AppState>, Json(payload): Json<PolicyBody>) -> Response {
    if payload.banned.len() > 64 {
        return bad_request("فهرست برنامه‌ها بیش از حد بلند است");
    }
    let kept = match state.set_process_policy(&payload.mode, &payload.banned) {
        Ok(kept) => kept,
        Err(message) => return bad_request(&message),
    };
    // The list is signed, so a device only enforces it after checking the key it
    // pinned at enrollment.
    let (sent, failed) = send_to_class(&state, state.policy_command()).await;
    Json(serde_json::json!({
        "ok": true,
        "mode": state.policy_mode(),
        "banned": kept,
        "sent": sent,
        "failed": failed
    }))
    .into_response()
}

async fn assignment_close(State(state): State<AppState>) -> Response {
    let Some(run) = state.close_assignment() else {
        return conflict("تکلیف بازی وجود ندارد");
    };
    let (sent, failed) = send_to_class(&state, AgentCommand::AssignmentStop { run: run as u64 }).await;
    Json(serde_json::json!({
        "ok": true,
        "run": run,
        "sent": sent,
        "failed": failed
    }))
    .into_response()
}

#[derive(Deserialize)]
struct LessonStartBody {
    title: String,
    #[serde(default)]
    note: String,
}

async fn lesson_start(
    State(state): State<AppState>,
    Json(body): Json<LessonStartBody>,
) -> Response {
    match state.start_lesson(&body.title, &body.note) {
        Ok(id) => Json(serde_json::json!({ "ok": true, "lesson": id })).into_response(),
        Err(message) => bad_request(&message),
    }
}

async fn lesson_close(State(state): State<AppState>) -> Response {
    match state.close_lesson() {
        Ok(()) => Json(serde_json::json!({ "ok": true })).into_response(),
        Err(message) => conflict(&message),
    }
}

async fn lesson_report_html(State(state): State<AppState>) -> Response {
    match state.lesson_report() {
        Some(report) => (
            [
                (
                    header::CONTENT_TYPE,
                    HeaderValue::from_static("text/html; charset=utf-8"),
                ),
                (header::CACHE_CONTROL, HeaderValue::from_static("no-store")),
            ],
            report.html(),
        )
            .into_response(),
        None => not_found("هیچ درسی ثبت نشده است"),
    }
}

async fn lesson_report_csv(State(state): State<AppState>) -> Response {
    match state.lesson_report() {
        Some(report) => (
            [
                (
                    header::CONTENT_TYPE,
                    HeaderValue::from_static("text/csv; charset=utf-8"),
                ),
                (
                    header::CONTENT_DISPOSITION,
                    HeaderValue::from_static("attachment; filename=lesson.csv"),
                ),
                (header::CACHE_CONTROL, HeaderValue::from_static("no-store")),
            ],
            report.csv(),
        )
            .into_response(),
        None => not_found("هیچ درسی ثبت نشده است"),
    }
}

async fn readiness_json(State(state): State<AppState>) -> Response {
    Json(serde_json::json!({ "devices": state.readiness_views() })).into_response()
}

/// Ask every connected device for a fresh inventory, which is what the
/// readiness check needs after the teacher installed a toolchain.
async fn readiness_refresh(State(state): State<AppState>) -> Response {
    let (sent, failed) = send_to_class(&state, AgentCommand::RequestInventory).await;
    Json(serde_json::json!({
        "ok": true,
        "devices": state.readiness_views(),
        "sent": sent,
        "failed": failed
    }))
    .into_response()
}

fn build_command(name: &str, payload: &CommandBody) -> Result<AgentCommand, String> {
    let command = match name {
        "message" => AgentCommand::ShowMessage {
            title: payload
                .title
                .clone()
                .unwrap_or_else(|| "پیام معلم".into()),
            body: payload.body.clone().unwrap_or_default(),
            timeout_secs: payload.timeout_secs.unwrap_or(0),
        },
        "overlay" => AgentCommand::ShowOverlay {
            title: payload
                .title
                .clone()
                .unwrap_or_else(|| "کلاس قفل است".into()),
            body: payload.body.clone().unwrap_or_else(|| {
                "لطفاً به صفحهٔ معلم نگاه کنید. این پوشش تا پایان کلاس می‌ماند.".into()
            }),
        },
        "overlay_off" => AgentCommand::DismissOverlay,
        "mute" => AgentCommand::MuteAudio { mute: true },
        "unmute" => AgentCommand::MuteAudio { mute: false },
        "lock" => AgentCommand::LockSession,
        "logoff" => AgentCommand::Logoff,
        "shutdown" => AgentCommand::Shutdown {
            delay_secs: payload.delay_secs.unwrap_or(0),
        },
        "restart" => AgentCommand::Restart {
            delay_secs: payload.delay_secs.unwrap_or(0),
        },
        "inventory" => AgentCommand::RequestInventory,
        "collect" => AgentCommand::CollectAssignments {
            folder: payload.folder.clone().unwrap_or_default(),
        },
        "ping" => AgentCommand::Ping,
        other => return Err(format!("فرمان ناشناخته است: {other}")),
    };
    Ok(command)
}

#[derive(Deserialize)]
struct GroupBody {
    /// Device ids the teacher ticked. Empty means "every connected device".
    #[serde(default)]
    ids: Vec<String>,
    command: String,
    title: Option<String>,
    body: Option<String>,
    timeout_secs: Option<u32>,
    delay_secs: Option<u32>,
    /// Assignment folder (`collect`).
    folder: Option<String>,
}

/// One teacher click applies an action to many students at once. The command is
/// built once, then sent independently to every session, so one dead link never
/// stops the rest of the class.
async fn group_command(State(state): State<AppState>, Json(payload): Json<GroupBody>) -> Response {
    if payload.ids.len() > 256 {
        return bad_request("دستگاه‌های یک درخواست بیش از حد زیاد است");
    }
    let command = match build_command(
        &payload.command,
        &CommandBody {
            command: payload.command.clone(),
            title: payload.title.clone(),
            body: payload.body.clone(),
            timeout_secs: payload.timeout_secs,
            delay_secs: payload.delay_secs,
            folder: payload.folder.clone(),
        },
    ) {
        Ok(command) => command,
        Err(message) => return bad_request(&message),
    };

    let targets: Vec<DeviceId> = if payload.ids.is_empty() {
        state
            .device_views()
            .into_iter()
            .filter(|device| device.authorized && device.connected)
            .filter_map(|device| DeviceId::from_hex(&device.id).ok())
            .collect()
    } else {
        payload
            .ids
            .iter()
            .filter_map(|id| parse_device(id))
            .collect()
    };
    if targets.is_empty() {
        return conflict("هیچ دستگاه متصلی نمی‌تواند این فرمان را اجرا کند");
    }

    let mut sent = 0usize;
    let mut failed = 0usize;
    for device in &targets {
        if !state.is_authorized(device) {
            failed += 1;
            continue;
        }
        let Some(sender) = state.sender(device) else {
            failed += 1;
            continue;
        };
        let request = CommandRequest {
            id: next_id(),
            command: command.clone(),
        };
        if sender.send(Message::Command(request)).await.is_ok() {
            sent += 1;
            state.with_runtime(device, |rt| {
                rt.last_command = Some("در حال اجرا…".into());
            });
            state.broadcast_device(*device);
        } else {
            failed += 1;
        }
    }

    let _ = state.audit.append(
        "Teacher",
        AuditAction::CommandIssued,
        None,
        &format!(
            "{} — ارسال گروهی به {sent} دستگاه ({failed} ناموفق)", command_label_fa(&payload.command)
        ),
    );
    Json(serde_json::json!({ "ok": true, "sent": sent, "failed": failed })).into_response()
}

/// Attendance sheet for the current class. UTF-8 with a BOM so Excel shows the
/// Persian headers correctly, and Jalali dates in the rows.
async fn attendance_csv(State(state): State<AppState>) -> Response {
    let now = netsupp_core::jalali::unix_seconds_now();
    let date = netsupp_core::jalali::from_unix_seconds(now);
    let mut csv = String::from(
        "ردیف,دستگاه,دانش‌آموز,وضعیت,متصل,نشانی شبکه,سیستم‌عامل,در حال پایش,آخرین بازدید,نسخهٔ عامل\n",
    );
    for (index, device) in state.device_views().into_iter().enumerate() {
        let row = [
            (index + 1).to_string(),
            device.name,
            device.student,
            device.presence_fa,
            if device.connected { "بله" } else { "خیر" }.to_string(),
            device.ip,
            device.os,
            if device.watching { "بله" } else { "خیر" }.to_string(),
            device.last_seen_fa,
            device.agent_version,
        ];
        csv.push_str(
            &row.iter()
                .map(|field| format!("\"{}\"", field.replace('"', "\"\"")))
                .collect::<Vec<_>>()
                .join(","),
        );
        csv.push('\n');
    }
    let filename = format!("attendance-{}-{}.csv", date.year, date.month);
    let mut body = String::with_capacity(csv.len() + 3);
    body.push('\u{feff}');
    body.push_str(&csv);
    let body = body.into_bytes();
    (
        [
            (
                header::CONTENT_TYPE,
                HeaderValue::from_static("text/csv; charset=utf-8"),
            ),
            (
                header::CONTENT_DISPOSITION,
                HeaderValue::from_str(&format!("attachment; filename=\"{filename}\""))
                    .unwrap_or_else(|_| HeaderValue::from_static("attachment")),
            ),
        ],
        body,
    )
        .into_response()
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
                return forbidden("مبدأ این درخواست مجاز نیست");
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
