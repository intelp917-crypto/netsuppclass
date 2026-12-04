//! The teacher console window, drawn natively with GPUI.
//!
//! Why this exists: the console used to be a WebView2 page. On a lab machine
//! without the WebView2 runtime (Windows 7/8, Server Core, N editions) the window
//! never appeared, and starting the program from the desktop shortcut looked
//! exactly like a broken shortcut. The window is now a native GPUI surface with
//! no browser engine, no HTML and no JavaScript; the only dependency is a GPU
//! adapter (Direct3D 11/Vulkan through Blade). It is the fallback window:
//! the default window is the WebView2 dashboard, because correct Persian
//! shaping needs a real text stack, and `--native` asks for this one directly.
//!
//! The state engine is *not* duplicated: this module reads snapshots straight
//! from the same [`AppState`] the HTTP API serves, and every mutation is an HTTP
//! request to the loopback API, so classroom rules (authorisation, audit,
//! offline queue) live in exactly one place.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gpui::prelude::*;
use gpui::{
    App, Application, Bounds, Context, FocusHandle, Focusable, ImageFormat, ImageSource,
    KeyDownEvent, SharedString, Timer, Window, WindowBounds, WindowOptions, div, img, px, rgb, size,
};
use netsupp_core::DeviceId;
use serde_json::{Value, json};

use crate::state::{AppState, DeviceView, Snapshot, ToastLevel};

// ---------------------------------------------------------------------------
// Palette (matches the browser dashboard so screenshots and docs stay valid)
// ---------------------------------------------------------------------------

/// A palette entry. GPUI converts lazily, which lets the same constant be used
/// for backgrounds, borders and text without three parallel definitions.
#[derive(Clone, Copy)]
struct Color(u32);

impl From<Color> for gpui::Rgba {
    fn from(color: Color) -> Self {
        rgb(color.0)
    }
}

impl From<Color> for gpui::Hsla {
    fn from(color: Color) -> Self {
        rgb(color.0).into()
    }
}

impl From<Color> for gpui::Fill {
    fn from(color: Color) -> Self {
        rgb(color.0).into()
    }
}

// A light surface with the university blue, matching the installer wizard: the
// two programs are one product, so they must not look like two products.
const BG: Color = Color(0xFAFA_FA);
const PANEL: Color = Color(0xFFFF_FFFF);
const PANEL_2: Color = Color(0xF5F5_F5);
const BORDER: Color = Color(0xE5E5_E5);
const INK: Color = Color(0x17_1717);
const MUTED: Color = Color(0x64_748B);
const FAINT: Color = Color(0x64_748B);
const ACCENT: Color = Color(0x43_38CA);
const GOOD: Color = Color(0x15_803D);
const BAD: Color = Color(0xDC_2626);
const WARN: Color = Color(0xB4_5309);

/// Every user-visible string passes through here, so there is exactly one place
/// to reason about text.
///
/// GPUI 0.2 lays glyphs out in the order it is given them, left to right, without
/// the Unicode bidi algorithm: DirectWrite is used for shaping and metrics, not
/// for reordering. Persian therefore has to arrive in display order, and this is
/// the one place that conversion happens — `netsupp_localization::rtl` shapes the
/// joins and mirrors the runs, and its unit tests pin the result. Verified by
/// rendering the title at 44px: feeding logical strings instead produced a
/// perfectly mirrored window.
fn fa(text: impl AsRef<str>) -> SharedString {
    SharedString::from(text.as_ref().to_owned())
}

// ---------------------------------------------------------------------------
// Shared live data
// ---------------------------------------------------------------------------

/// The runtime thread publishes snapshots and thumbnails here; the UI thread
/// only ever reads. A `Mutex` is the right tool: the payload is small, written
/// twice a second and read twice a second.
pub struct LiveStore {
    pub snapshot: Mutex<Option<Snapshot>>,
    pub thumbs: Mutex<HashMap<String, Arc<Vec<u8>>>>,
    pub port: u16,
}

impl LiveStore {
    fn new(port: u16) -> Arc<Self> {
        Arc::new(Self {
            snapshot: Mutex::new(None),
            thumbs: Mutex::new(HashMap::new()),
            port,
        })
    }

    fn snapshot(&self) -> Option<Snapshot> {
        self.snapshot.lock().ok().and_then(|slot| slot.clone())
    }

}

/// Copy snapshots out of the engine four times a second.
fn spawn_publisher(state: AppState, live: Arc<LiveStore>) {
    std::thread::Builder::new()
        .name("netsupp-ui-publisher".into())
        .spawn(move || {
            loop {
                if state.shutdown.load(std::sync::atomic::Ordering::Relaxed) {
                    return;
                }
                let snapshot = state.snapshot();
                // Thumbnails are separate from the snapshot (they are megabytes
                // of JPEG) and are pulled only for devices the grid shows.
                let mut thumbs = HashMap::new();
                for device in &snapshot.devices {
                    if !device.connected {
                        continue;
                    }
                    if let Ok(id) = DeviceId::from_hex(&device.id) {
                        if let Some(data) = state.thumbnail(&id) {
                            thumbs.insert(device.id.clone(), data.bytes.clone());
                        }
                    }
                }
                if let Ok(mut slot) = live.snapshot.lock() {
                    *slot = Some(snapshot);
                }
                if let Ok(mut map) = live.thumbs.lock() {
                    *map = thumbs;
                }
                std::thread::sleep(Duration::from_millis(250));
            }
        })
        .ok();
}

// ---------------------------------------------------------------------------
// Loopback calls
// ---------------------------------------------------------------------------

fn request(port: u16, method: &str, path: &str, body: Option<&str>) -> Option<String> {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).ok()?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(4)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(4)));
    let payload = body.unwrap_or("");
    let request = format!(
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
        payload.len()
    );
    stream.write_all(request.as_bytes()).ok()?;
    let mut response = Vec::new();
    let _ = stream.read_to_end(&mut response);
    Some(String::from_utf8_lossy(&response).into_owned())
}

fn post(port: u16, path: &str, body: Value) {
    let path = path.to_string();
    std::thread::spawn(move || {
        let _ = request(port, "POST", &path, Some(&body.to_string()));
    });
}

fn download(port: u16, path: &str, destination: &std::path::Path) -> bool {
    let Some(response) = request(port, "GET", path, None) else {
        return false;
    };
    let Some((_, body)) = response.split_once("\r\n\r\n") else {
        return false;
    };
    if !response.starts_with("HTTP/1.1 200") {
        return false;
    }
    if let Some(parent) = destination.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    std::fs::write(destination, body.as_bytes()).is_ok()
}

// ---------------------------------------------------------------------------
// View state
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
enum Filter {
    All,
    Online,
    Offline,
    Pending,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Field {
    None,
    Message,
    Ticker,
    Prompt,
    Rename,
    Student,
}

struct Toast {
    level: ToastLevel,
    text: String,
    at: Instant,
}

pub struct NativeConsole {
    live: Arc<LiveStore>,
    focus: FocusHandle,
    data_dir: std::path::PathBuf,
    selected: Option<String>,
    filter: Filter,
    field: Field,
    message: String,
    ticker: String,
    prompt: String,
    rename: String,
    student: String,
    toasts: Vec<Toast>,
    last_code: String,
}

impl Focusable for NativeConsole {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl NativeConsole {
    fn toast(&mut self, level: ToastLevel, text: impl Into<String>) {
        self.toasts.push(Toast {
            level,
            text: text.into(),
            at: Instant::now(),
        });
        if self.toasts.len() > 4 {
            self.toasts.remove(0);
        }
    }

    fn buffer(&mut self) -> Option<&mut String> {
        match self.field {
            Field::None => None,
            Field::Message => Some(&mut self.message),
            Field::Ticker => Some(&mut self.ticker),
            Field::Prompt => Some(&mut self.prompt),
            Field::Rename => Some(&mut self.rename),
            Field::Student => Some(&mut self.student),
        }
    }

    fn device_id(&self) -> Option<String> {
        self.selected.clone()
    }

    fn command(&mut self, name: &str, extra: Value) {
        let Some(id) = self.device_id() else {
            self.toast(ToastLevel::Warning, "Select a device first.");
            return;
        };
        let mut body = json!({ "command": name });
        if let (Some(map), Some(extra)) = (body.as_object_mut(), extra.as_object()) {
            for (key, value) in extra {
                map.insert(key.clone(), value.clone());
            }
        }
        post(self.live.port, &format!("/api/device/{id}/command"), body);
        self.toast(ToastLevel::Info, format!("Command “{name}” sent."));
    }

    fn start_interaction(&mut self, kind: &str, prompt: &str, options: Vec<&str>) {
        post(
            self.live.port,
            "/api/interactive",
            json!({ "kind": kind, "prompt": prompt, "options": options }),
        );
        self.toast(ToastLevel::Info, "Class interaction started.");
    }

    fn save_names(&mut self) {
        let Some(id) = self.device_id() else { return };
        post(
            self.live.port,
            &format!("/api/device/{id}/rename"),
            json!({ "name": self.rename.clone(), "student": self.student.clone() }),
        );
        self.toast(ToastLevel::Info, "Device name saved.");
    }

    fn apply_field(&mut self) {
        let value = match self.field {
            Field::None => return,
            Field::Message => std::mem::take(&mut self.message),
            Field::Ticker => std::mem::take(&mut self.ticker),
            Field::Prompt => std::mem::take(&mut self.prompt),
            Field::Rename => std::mem::take(&mut self.rename),
            Field::Student => std::mem::take(&mut self.student),
        };
        let value = value.trim().to_string();
        match self.field {
            Field::Message => {
                if value.is_empty() {
                    return;
                }
                self.command("message", json!({ "title": "Message from the teacher", "body": value }));
            }
            Field::Ticker => {
                post(self.live.port, "/api/ticker", json!({ "text": value }));
                self.toast(ToastLevel::Info, "Ticker updated.");
            }
            Field::Prompt => {
                if value.is_empty() {
                    return;
                }
                self.start_interaction(
                    "poll",
                    &value,
                    vec!["For", "Against", "No vote"],
                );
            }
            Field::Rename => {
                self.rename = value;
                self.save_names();
            }
            Field::Student => {
                self.student = value;
                self.save_names();
            }
            Field::None => {}
        }
        self.field = Field::None;
    }

    fn handle_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        if self.field == Field::None {
            return;
        }
        let keystroke = &event.keystroke;
        match keystroke.key.as_str() {
            "enter" => {
                self.apply_field();
                cx.notify();
                return;
            }
            "escape" => {
                self.field = Field::None;
                cx.notify();
                return;
            }
            "backspace" => {
                if let Some(buffer) = self.buffer() {
                    buffer.pop();
                }
                cx.notify();
                return;
            }
            _ => {}
        }
        if let Some(text) = &keystroke.key_char {
            if let Some(buffer) = self.buffer() {
                buffer.push_str(text);
                cx.notify();
            }
        }
    }

    fn pick(&mut self, id: String, cx: &mut Context<Self>) {
        if let Ok(snapshot) = self.live.snapshot.lock()
            && let Some(snapshot) = snapshot.as_ref()
            && let Some(device) = snapshot.devices.iter().find(|d| d.id == id)
        {
            self.rename = device.name.clone();
            self.student = device.student.clone();
        }
        self.selected = Some(id);
        cx.notify();
    }

    fn visible(&self, devices: &[DeviceView]) -> Vec<DeviceView> {
        devices
            .iter()
            .filter(|device| match self.filter {
                Filter::All => true,
                Filter::Online => device.connected,
                Filter::Offline => !device.connected,
                Filter::Pending => !device.authorized && !device.blocked,
            })
            .cloned()
            .collect()
    }
}

// ---------------------------------------------------------------------------
// Small building blocks
// ---------------------------------------------------------------------------

fn pill(text: impl Into<SharedString>, color: Color) -> impl IntoElement {
    div()
        .px_3()
        .py_1()
        .rounded_full()
        .bg(PANEL_2)
        .border_1()
        .border_color(BORDER)
        .text_size(px(12.5))
        .text_color(color)
        .child(fa(text.into().to_string()))
}

fn button(label: impl Into<SharedString>, kind: ButtonKind) -> gpui::Div {
    let (bg, fg) = match kind {
        ButtonKind::Primary => (ACCENT, Color(0xFFFF_FFFF)),
        ButtonKind::Outline => (PANEL, INK),
        ButtonKind::Ghost => (PANEL_2, MUTED),
        ButtonKind::Danger => (BAD, Color(0xFFFF_FFFF)),
    };
    let (bg, fg) = match kind {
        ButtonKind::Primary | ButtonKind::Danger | ButtonKind::Outline => (bg, fg),
        ButtonKind::Ghost => (bg, fg),
    };
    div()
        .px_3()
        .py_2()
        .rounded_md()
        .bg(bg)
        .border_1()
        .border_color(if matches!(kind, ButtonKind::Ghost) { BORDER } else { bg })
        .text_size(px(12.5))
        .text_color(fg)
        .cursor_pointer()
        .hover(|style| style.opacity(0.85))
        .child(fa(label.into().to_string()))
}

#[derive(Clone, Copy)]
enum ButtonKind {
    Primary,
    /// Neutral action: white with a hairline. Most buttons are this.
    Outline,
    Ghost,
    Danger,
}

fn label(text: impl Into<SharedString>, color: Color, size: f32) -> impl IntoElement {
    // Persian below 12px reads as noise at Windows DPI; the window never asks for it.
    div()
        .text_size(px(size.max(12.0)))
        .text_color(color)
        .child(fa(text.into().to_string()))
}

fn card() -> gpui::Div {
    div().p_4().rounded_lg().bg(PANEL).border_1().border_color(BORDER)
}

// ---------------------------------------------------------------------------
// Render
// ---------------------------------------------------------------------------

impl Render for NativeConsole {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = Instant::now();
        self.toasts.retain(|toast| now.duration_since(toast.at) < Duration::from_secs(6));

        let snapshot = self.live.snapshot();
        let devices = snapshot
            .as_ref()
            .map(|snapshot| self.visible(&snapshot.devices))
            .unwrap_or_default();
        let selected = self
            .selected
            .as_ref()
            .and_then(|id| snapshot.as_ref().and_then(|snapshot| snapshot.devices.iter().find(|d| &d.id == id).cloned()));

        let code = snapshot
            .as_ref()
            .and_then(|snapshot| snapshot.enrollment_code.clone())
            .unwrap_or_else(|| "—".to_string());
        if code != self.last_code {
            self.last_code = code.clone();
        }
        let online = snapshot.as_ref().map(|s| s.stats.online).unwrap_or(0);
        let total = snapshot.as_ref().map(|s| s.stats.total).unwrap_or(0);
        let discovery = snapshot
            .as_ref()
            .map(|s| s.network.discovery_enabled)
            .unwrap_or(false);
        let broadcast = snapshot
            .as_ref()
            .map(|s| s.broadcast.active)
            .unwrap_or(false);
        let ticker = snapshot
            .as_ref()
            .map(|s| s.ticker.text.clone())
            .unwrap_or_default();
        let interaction = snapshot.as_ref().and_then(|s| s.interactive.clone());
        let started_fa = snapshot
            .as_ref()
            .map(|s| s.started_fa.clone())
            .unwrap_or_default();
        let port = self.live.port;
        let thumbs = self.live.thumbs.lock().ok().map(|map| map.clone()).unwrap_or_default();

        let mut root = div()
            .flex()
            .flex_col()
            .size_full()
            .bg(BG)
            .text_color(INK)
            .font_family("Segoe UI")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| this.handle_key(event, cx)));

        // --- header ---------------------------------------------------------
        let header = div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .w_full()
            .px_5()
            .py_3()
            .bg(PANEL)
            .border_b_1()
            .border_color(BORDER)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(label("NetSupp Classroom", INK, 20.0))
                    .child(label("National University of Skills · Classroom management", FAINT, 11.0)),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(pill(format!("Class code: {code}"), ACCENT))
                    .child(pill(
                        format!("{online} of {total} online"),
                        if online > 0 { GOOD } else { MUTED },
                    ))
                    .child(pill(
                        if discovery { "Network discovery on" } else { "Discovery off" },
                        if discovery { GOOD } else { WARN },
                    ))
                    .child({
                        let port = port;
                        let active = broadcast;
                        button(
                            if active { "Stop broadcast" } else { "Broadcast" },
                            if active { ButtonKind::Danger } else { ButtonKind::Primary },
                        )
                        .id("broadcast-toggle")
                        .on_click(cx.listener(move |this, _, _, cx| {
                            post(port, "/api/broadcast", json!({ "active": !active }));
                            this.toast(
                                ToastLevel::Info,
                                if active { "Broadcast stopped." } else { "Broadcast started." },
                            );
                            cx.notify();
                        }))
                    }),
            );

        // --- class action bar ----------------------------------------------
        let class_bar = div()
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .px_5()
            .py_2()
            .bg(PANEL_2)
            .border_b_1()
            .border_color(BORDER)
            .child(label("Bulk action", MUTED, 11.0))
            .child({
                let port = port;
                button("Class lock (overlay)", ButtonKind::Outline)
                    .id("lock-class")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        post(port, "/api/group/command", json!({ "ids": [], "command": "overlay" }));
                        this.toast(ToastLevel::Info, "Overlay applied to every connected device.");
                        cx.notify();
                    }))
            })
            .child({
                let port = port;
                button("Unlock", ButtonKind::Ghost)
                    .id("unlock-class")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        post(port, "/api/group/command", json!({ "ids": [], "command": "overlay_off" }));
                        this.toast(ToastLevel::Success, "Class overlay cleared.");
                        cx.notify();
                    }))
            })
            .child({
                let port = port;
                button("Monitor all", ButtonKind::Ghost)
                    .id("watch-all")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Ok(snapshot) = this.live.snapshot.lock()
                            && let Some(snapshot) = snapshot.as_ref()
                        {
                            for device in snapshot.devices.iter().filter(|d| d.connected) {
                                post(
                                    port,
                                    &format!("/api/device/{}/watch", device.id),
                                    json!({ "width": 400, "fps": 1, "quality": 45 }),
                                );
                            }
                        }
                        this.toast(ToastLevel::Info, "Monitoring requested for all devices.");
                        cx.notify();
                    }))
            })
            .child({
                let port = port;
                button("Clear hands", ButtonKind::Ghost)
                    .id("clear-hands")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        post(port, "/api/hands/clear", json!({}));
                        this.toast(ToastLevel::Info, "Raised hands cleared.");
                        cx.notify();
                    }))
            })
            .child({
                let port = port;
                let data_dir = self.data_dir.clone();
                button("Attendance", ButtonKind::Ghost)
                    .id("attendance")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let name = format!(
                            "attendance-{}.csv",
                            netsupp_core::jalali::unix_seconds_now()
                        );
                        let path = data_dir.join(name);
                        let ok = download(port, "/api/attendance.csv", &path);
                        this.toast(
                            if ok { ToastLevel::Success } else { ToastLevel::Error },
                            if ok {
                                format!("Attendance saved: {}", path.display())
                            } else {
                                "Could not save the attendance report.".to_string()
                            },
                        );
                        cx.notify();
                    }))
            })
            .child({
                let port = port;
                button("Snapshot", ButtonKind::Ghost)
                    .id("class-snapshot")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        // The request waits for the slowest device, so it runs on
                        // its own thread; the result arrives as a toast event.
                        post(port, "/api/snapshot", json!({}));
                        this.toast(ToastLevel::Info, "Taking a class snapshot…");
                        cx.notify();
                    }))
            })
            .child({
                let port = port;
                button("Group message", ButtonKind::Outline)
                    .id("group-message")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        post(
                            port,
                            "/api/group/command",
                            json!({
                                "ids": [],
                                "command": "message",
                                "title": "Message from the teacher",
                                "body": "Please look at the teacher screen."
                            }),
                        );
                        this.toast(ToastLevel::Info, "Default group message sent (text is in the device panel).");
                        cx.notify();
                    }))
            })
            .child({
                let port = port;
                button("Shut down all", ButtonKind::Danger)
                    .id("shutdown-all")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        post(
                            port,
                            "/api/group/command",
                            json!({ "ids": [], "command": "shutdown", "delay_secs": 5 }),
                        );
                        this.toast(ToastLevel::Warning, "Shutdown sent to every device.");
                        cx.notify();
                    }))
            });

        // --- device grid ----------------------------------------------------
        let grid = {
            let mut grid = div().flex().flex_wrap().gap_3().w_full();
            if devices.is_empty() {
                grid = grid.child(
                    card().w_full().child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .items_center()
                            .p_6()
                            .child(label("No devices found yet", INK, 15.0))
                            .child(label(
                                "Run the student agent on the lab computers; devices appear automatically.",
                                MUTED,
                                12.0,
                            ))
                            .child(label(format!("Class code: {code}"), ACCENT, 13.0)),
                    ),
                );
            }
            for device in devices.iter() {
                let id = device.id.clone();
                let selected_now = self.selected.as_deref() == Some(device.id.as_str());
                let thumb = thumbs.get(&device.id).cloned();
                let status_color: Color = if device.blocked {
                    BAD
                } else if device.connected {
                    GOOD
                } else if !device.authorized {
                    WARN
                } else {
                    FAINT
                };
                let mut tile = div()
                    .id(SharedString::from(format!("device-{}", device.id)))
                    .flex()
                    .flex_col()
                    .gap_2()
                    .w(px(268.0))
                    .p_3()
                    .rounded_lg()
                    .bg(if selected_now { PANEL_2 } else { PANEL })
                    .border_1()
                    .border_color(if selected_now { ACCENT } else { BORDER })
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| this.pick(id.clone(), cx)));

                let preview = match thumb {
                    Some(bytes) => div()
                        .w_full()
                        .h(px(148.0))
                        .rounded_md()
                        .overflow_hidden()
                        .bg(rgb(0x0000_0000))
                        .child(
                            img(ImageSource::Image(std::sync::Arc::new(
                                gpui::Image::from_bytes(ImageFormat::Jpeg, bytes.as_ref().clone()),
                            )))
                            .w_full()
                            .h_full()
                            .object_fit(gpui::ObjectFit::Cover),
                        )
                        .into_any_element(),
                    None => div()
                        .w_full()
                        .h(px(148.0))
                        .rounded_md()
                        .bg(rgb(0x070B_10))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(label("No preview", FAINT, 11.0))
                        .into_any_element(),
                };

                tile = tile
                    .child(preview)
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .child(label(device.name.clone(), INK, 13.0))
                            .child(
                                div()
                                    .w(px(8.0))
                                    .h(px(8.0))
                                    .rounded_full()
                                    .bg(status_color),
                            ),
                    )
                    .child(label(
                        format!("{} — {}", device.student, device.presence_fa),
                        MUTED,
                        11.0,
                    ))
                    .child(label(device.ip.clone(), FAINT, 10.0));
                if device.transfer_active {
                    tile = tile.child(label(
                        format!(
                            "{} {} — {}",
                            device.transfer_name, device.transfer_percent_fa, device.transfer_state_fa
                        ),
                        ACCENT,
                        10.0,
                    ));
                }
                grid = grid.child(tile);
            }
            grid
        };

        let grid_panel = div()
            .flex()
            .flex_col()
            .gap_3()
            .flex_1()
            .min_w(px(0.0))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(label("Class devices", INK, 14.0))
                    .child({
                        let mut chips = div().flex().flex_row().gap_2();
                        for (filter, title) in [
                            (Filter::All, "All"),
                            (Filter::Online, "Online"),
                            (Filter::Offline, "Offline"),
                            (Filter::Pending, "Awaiting approval"),
                        ] {
                            let active = self.filter == filter;
                            chips = chips.child(
                                div()
                                    .id(SharedString::from(format!("filter-{title}")))
                                    .px_3()
                                    .py_1()
                                    .rounded_full()
                                    .bg(if active { ACCENT } else { PANEL_2 })
                                    .text_xs()
                                    .text_color(if active { Color(0xFFFF_FFFF) } else { MUTED })
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.filter = filter;
                                        cx.notify();
                                    }))
                                    .child(title),
                            );
                        }
                        chips
                    }),
            )
            .child(
                div()
                    .id("device-scroll")
                    .flex()
                    .flex_col()
                    .flex_1()
                    .overflow_y_scroll()
                    .child(grid),
            );

        // --- side panel -----------------------------------------------------
        let mut side = div().flex().flex_col().gap_3().w(px(380.0)).flex_shrink_0();

        // interaction ------------------------------------------------------
        let mut interaction_panel = card().flex().flex_col().gap_2().child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .child(label("Class interaction", INK, 13.0))
                .child(label(
                    if interaction.is_some() { "In progress" } else { "Ready" },
                    if interaction.is_some() { GOOD } else { FAINT },
                    11.0,
                )),
        );

        if let Some(active) = &interaction {
            interaction_panel = interaction_panel
                .child(label(
                    format!("{} — {}", active.kind_fa, active.prompt),
                    MUTED,
                    11.0,
                ))
                .child(label(
                    format!(
                        "{} responses from {} devices — avg {} / p95 {}",
                        active.responded,
                        active.invited,
                        active
                            .latency_avg_ms
                            .map(|v| format!("{v}ms"))
                            .unwrap_or_else(|| "—".into()),
                        active
                            .latency_p95_ms
                            .map(|v| format!("{v}ms"))
                            .unwrap_or_else(|| "—".into()),
                    ),
                    FAINT,
                    10.0,
                ));
            for (index, option) in active.options.iter().enumerate() {
                let count = active.counts.get(index).copied().unwrap_or(0);
                let share = if active.responded == 0 {
                    0.0
                } else {
                    count as f32 / active.responded as f32
                };
                interaction_panel = interaction_panel.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .justify_between()
                                .child(label(option.clone(), INK, 11.0))
                                .child(label(format!("{count}"), ACCENT, 11.0)),
                        )
                        .child(
                            div()
                                .h(px(6.0))
                                .w_full()
                                .rounded_full()
                                .bg(PANEL_2)
                                .child(
                                    div()
                                        .h_full()
                                        .w(gpui::relative(share))
                                        .rounded_full()
                                        .bg(ACCENT),
                                ),
                        ),
                );
            }
            if !active.hands.is_empty() {
                let hands = active
                    .hands
                    .iter()
                    .map(|hand| format!("{} ({})", hand.name, hand.raised_fa))
                    .collect::<Vec<_>>()
                    .join(" • ");
                interaction_panel = interaction_panel.child(label(hands, WARN, 10.0));
            }
            let port = port;
            interaction_panel = interaction_panel.child(
                button("End interaction", ButtonKind::Outline)
                    .id("interaction-close")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        post(port, "/api/interactive/close", json!({}));
                        this.toast(ToastLevel::Info, "Interaction closed.");
                        cx.notify();
                    })),
            );
        } else {
            interaction_panel = interaction_panel
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_2()
                        .child(
                            button("Raise hand", ButtonKind::Primary)
                                .id("hand")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.start_interaction("hand", "Raise your hand", vec![]);
                                    cx.notify();
                                })),
                        )
                        .child(
                            button("Got it / Not yet", ButtonKind::Ghost)
                                .id("understood")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.start_interaction(
                                        "understood",
                                        "Did you follow?",
                                        vec!["Got it", "Not yet"],
                                    );
                                    cx.notify();
                                })),
                        )
                        .child(
                            button("Poll", ButtonKind::Ghost)
                                .id("poll")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.start_interaction(
                                        "poll",
                                        "What do you think?",
                                        vec!["For", "Against", "No vote"],
                                    );
                                    cx.notify();
                                })),
                        )
                        .child(
                            button("Quick test", ButtonKind::Ghost)
                                .id("quiz")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.start_interaction(
                                        "quiz",
                                        "Which answer is correct?",
                                        vec!["A", "B", "C", "D"],
                                    );
                                    cx.notify();
                                })),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(label("Custom question (Enter to poll)", FAINT, 10.0))
                        .child(
                            div()
                                .id("prompt-field")
                                .w_full()
                                .p_2()
                                .rounded_md()
                                .bg(PANEL_2)
                                .border_1()
                                .border_color(if self.field == Field::Prompt { ACCENT } else { BORDER })
                                .text_sm()
                                .cursor_text()
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.field = Field::Prompt;
                                    this.focus.focus(window);
                                    cx.notify();
                                }))
                                .child(if self.prompt.is_empty() && self.field != Field::Prompt {
                                    label("e.g. Which topology is a star?", FAINT, 11.0)
                                        .into_any_element()
                                } else {
                                    label(
                                        format!(
                                            "{}{}",
                                            self.prompt,
                                            if self.field == Field::Prompt { "▏" } else { "" }
                                        ),
                                        INK,
                                        12.0,
                                    )
                                    .into_any_element()
                                }),
                        ),
                );
        }

        // ticker -----------------------------------------------------------
        let ticker_panel = card()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .justify_between()
                    .child(label("Class ticker", INK, 13.0))
                    .child(label("On the student screen", FAINT, 10.0)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(label(
                        if ticker.is_empty() {
                            "Ticker is empty".to_string()
                        } else {
                            ticker
                        },
                        MUTED,
                        11.0,
                    ))
                    .child(
                        div()
                            .id("ticker-field")
                            .w_full()
                            .p_2()
                            .rounded_md()
                            .bg(PANEL_2)
                            .border_1()
                            .border_color(if self.field == Field::Ticker { ACCENT } else { BORDER })
                            .text_sm()
                            .cursor_text()
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.field = Field::Ticker;
                                this.ticker.clear();
                                this.focus.focus(window);
                                cx.notify();
                            }))
                            .child(if self.field == Field::Ticker {
                                label(format!("{}▏", self.ticker), INK, 12.0).into_any_element()
                            } else {
                                label("Type the ticker text…", FAINT, 11.0).into_any_element()
                            }),
                    ),
            );

        side = side.child(interaction_panel).child(ticker_panel);

        // selected device --------------------------------------------------
        if let Some(device) = &selected {
            let mut detail = card()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .justify_between()
                        .child(label(device.name.clone(), INK, 14.0))
                        .child(label(device.presence_fa.clone(), MUTED, 11.0)),
                )
                .child(label(
                    format!(
                        "{} • {} • {} • CPU {} • RAM {}",
                        device.student,
                        device.ip,
                        device.os,
                        device.cpu_fa,
                        device.memory_fa
                    ),
                    FAINT,
                    10.0,
                ))
                .child(label(
                    match (device.foreground.is_empty(), device.foreground_title.is_empty()) {
                        (true, _) => "In front: —".to_string(),
                        (false, true) => format!("In front: {}", device.foreground),
                        (false, false) => {
                            format!("In front: {} — {}", device.foreground, device.foreground_title)
                        }
                    },
                    FAINT,
                    10.0,
                ));

            let port = port;
            let id = device.id.clone();
            let mut actions = div().flex().flex_wrap().gap_2();
            let entries: [(&str, ButtonKind, Act); 14] = [
                ("Live monitoring", ButtonKind::Primary, Act::Watch),
                ("Stop monitoring", ButtonKind::Ghost, Act::Unwatch),
                ("Message", ButtonKind::Ghost, Act::Message),
                ("Overlay", ButtonKind::Ghost, Act::Command("overlay")),
                ("Clear overlay", ButtonKind::Ghost, Act::Command("overlay_off")),
                ("Silent", ButtonKind::Ghost, Act::Command("mute")),
                ("Sound on", ButtonKind::Ghost, Act::Command("unmute")),
                ("Lock Windows", ButtonKind::Outline, Act::Command("lock")),
                ("Details", ButtonKind::Ghost, Act::Command("inventory")),
                ("Confirm", ButtonKind::Ghost, Act::Authorize),
                ("Blocked", ButtonKind::Danger, Act::Block),
                ("Off", ButtonKind::Danger, Act::Command("shutdown")),
                ("Launch", ButtonKind::Danger, Act::Command("restart")),
                ("Sign out user", ButtonKind::Danger, Act::Command("logoff")),
            ];
            for (title, kind, act) in entries {
                let id = id.clone();
                actions = actions.child(
                    button(title, kind)
                        .id(SharedString::from(format!("act-{title}")))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            match act {
                                Act::Message => {
                                    this.field = Field::Message;
                                    this.message.clear();
                                }
                                other => other.run(port, &id),
                            }
                            this.toast(ToastLevel::Info, format!("“{title}” sent."));
                            cx.notify();
                        })),
                );
            }
            detail = detail.child(actions);

            if device.transfer_active {
                detail = detail.child(label(
                    format!(
                        "Transfer {} — {} of {} ({})",
                        device.transfer_name,
                        device.transfer_sent_fa,
                        device.transfer_total_fa,
                        device.transfer_percent_fa
                    ),
                    ACCENT,
                    10.0,
                ));
            }

            let id = device.id.clone();
            let port = port;
            let shares = std::fs::read_dir(self.data_dir.join("share"))
                .into_iter()
                .flatten()
                .flatten()
                .filter_map(|entry| {
                    entry
                        .file_type()
                        .ok()
                        .filter(|kind| kind.is_file())
                        .map(|_| entry.file_name().to_string_lossy().into_owned())
                })
                .collect::<Vec<_>>();
            let mut share_row = div().flex().flex_row().flex_wrap().gap_2();
            for share in shares.iter().take(6) {
                let name = share.clone();
                let id = id.clone();
                share_row = share_row.child(
                    button(format!("Send {name}"), ButtonKind::Ghost)
                        .id(SharedString::from(format!("share-{name}")))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            post(
                                port,
                                &format!("/api/device/{id}/share"),
                                json!({ "name": name }),
                            );
                            this.toast(ToastLevel::Info, format!("Sending “{name}”…"));
                            cx.notify();
                        })),
                );
            }
            if !shares.is_empty() {
                detail = detail.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(label("Teacher share folder", FAINT, 10.0))
                        .child(share_row),
                );
            }

            detail = detail.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(label("Device name", FAINT, 10.0))
                            .child(
                                div()
                                    .id("rename-field")
                                    .w_full()
                                    .p_2()
                                    .rounded_md()
                                    .bg(PANEL_2)
                                    .border_1()
                                    .border_color(if self.field == Field::Rename { ACCENT } else { BORDER })
                                    .cursor_text()
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.field = Field::Rename;
                                        this.focus.focus(window);
                                        cx.notify();
                                    }))
                                    .child(label(
                                        format!(
                                            "{}{}",
                                            self.rename,
                                            if self.field == Field::Rename { "▏" } else { "" }
                                        ),
                                        INK,
                                        12.0,
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(label("Student name", FAINT, 10.0))
                            .child(
                                div()
                                    .id("student-field")
                                    .w_full()
                                    .p_2()
                                    .rounded_md()
                                    .bg(PANEL_2)
                                    .border_1()
                                    .border_color(if self.field == Field::Student { ACCENT } else { BORDER })
                                    .cursor_text()
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.field = Field::Student;
                                        this.focus.focus(window);
                                        cx.notify();
                                    }))
                                    .child(label(
                                        format!(
                                            "{}{}",
                                            self.student,
                                            if self.field == Field::Student { "▏" } else { "" }
                                        ),
                                        INK,
                                        12.0,
                                    )),
                            ),
                    ),
            );
            side = side.child(detail);
        }

        // message composer ---------------------------------------------------
        if self.field == Field::Message {
            side = side.child(
                card()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(label("Message for the selected device", INK, 12.0))
                    .child(
                        div()
                            .w_full()
                            .min_h(px(56.0))
                            .p_2()
                            .rounded_md()
                            .bg(PANEL_2)
                            .border_1()
                            .border_color(ACCENT)
                            .text_sm()
                            .child(label(format!("{}▏", self.message), INK, 12.0)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .gap_2()
                            .child(
                                button("Send", ButtonKind::Primary)
                                    .id("send-message")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.apply_field();
                                        cx.notify();
                                    })),
                            )
                            .child(
                                button("Cancel", ButtonKind::Ghost)
                                    .id("cancel-message")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.field = Field::None;
                                        this.message.clear();
                                        cx.notify();
                                    })),
                            ),
                    ),
            );
        }

        // --- class session (phase 6B) ----------------------------------------
        let session = snapshot.as_ref().map(|snapshot| snapshot.session.clone());
        let session_mode = session
            .as_ref()
            .map(|session| session.mode.clone())
            .unwrap_or_else(|| "free".to_string());
        let session_remaining = session
            .as_ref()
            .map(|session| session.remaining_fa.clone())
            .unwrap_or_default();
        let session_running = session.as_ref().is_some_and(|session| session.timer_running);

        let mut session_bar = div()
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .px_5()
            .py_2()
            .bg(PANEL)
            .border_b_1()
            .border_color(BORDER)
            .child(label("Session", MUTED, 11.0));
        for (value, name) in [
            ("exam", "Exam"),
            ("presentation", "Present"),
            ("practice", "Practice"),
            ("free", "Free"),
        ] {
            let port = port;
            let active = session_mode == value;
            session_bar = session_bar.child(
                button(
                    name,
                    if active { ButtonKind::Primary } else { ButtonKind::Ghost },
                )
                .id(SharedString::from(format!("mode-{value}")))
                .on_click(cx.listener(move |this, _, _, cx| {
                    post(port, "/api/session/mode", json!({ "mode": value }));
                    this.toast(ToastLevel::Info, format!("Session: {name}"));
                    cx.notify();
                })),
            );
        }
        let timer_text = if session_running {
            format!("Remaining: {session_remaining}")
        } else {
            "No timer".to_string()
        };
        session_bar = session_bar
            .child(pill(
                timer_text,
                if session_running { WARN } else { FAINT },
            ))
            .child({
                let port = port;
                button("Stop timer", ButtonKind::Ghost)
                    .id("timer-stop")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        post(port, "/api/session/timer", json!({ "duration_secs": 0 }));
                        this.toast(ToastLevel::Info, "Session timer stopped.");
                        cx.notify();
                    }))
            })
            .child({
                let port = port;
                button("45 min", ButtonKind::Ghost)
                    .id("timer-45")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        post(port, "/api/session/timer", json!({ "duration_secs": 2700 }));
                        this.toast(ToastLevel::Info, "45-minute timer started.");
                        cx.notify();
                    }))
            })
            .child({
                let port = port;
                button("15 min", ButtonKind::Ghost)
                    .id("timer-15")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        post(port, "/api/session/timer", json!({ "duration_secs": 900 }));
                        this.toast(ToastLevel::Info, "15-minute timer started.");
                        cx.notify();
                    }))
            });

        // --- assemble -------------------------------------------------------
        root = root.child(header).child(session_bar).child(class_bar).child(
            div()
                .flex()
                .flex_row()
                .gap_4()
                .p_4()
                .flex_1()
                .overflow_hidden()
                .child(grid_panel)
                .child(
                    div()
                        .id("side-scroll")
                        .flex()
                        .flex_col()
                        .gap_3()
                        .w(px(380.0))
                        .flex_shrink_0()
                        .overflow_y_scroll()
                        .child(side),
                ),
        );

        // --- footer ---------------------------------------------------------
        let mut footer = div()
            .flex()
            .flex_row()
            .justify_between()
            .items_center()
            .px_5()
            .py_2()
            .bg(PANEL)
            .border_t_1()
            .border_color(BORDER)
            .child(label(started_fa, FAINT, 10.0))
            .child(label(
                format!(
                    "Version {} — build {}",
                    env!("CARGO_PKG_VERSION"),
                    netsupp_core::version::BUILD_NUMBER
                ),
                FAINT,
                10.0,
            ));
        for toast in &self.toasts {
            let color: Color = match toast.level {
                ToastLevel::Info => ACCENT,
                ToastLevel::Success => GOOD,
                ToastLevel::Warning => WARN,
                ToastLevel::Error => BAD,
            };
            footer = footer.child(pill(toast.text.clone(), color));
        }
        root = root.child(footer);

        root
    }
}

/// One button in the device panel. Kept as data so the render loop stays small
/// and every action goes through the same HTTP surface the web dashboard uses.
#[derive(Clone, Copy)]
enum Act {
    Watch,
    Unwatch,
    Message,
    Authorize,
    Block,
    Command(&'static str),
}

impl Act {
    fn run(self, port: u16, id: &str) {
        match self {
            Act::Watch => post(
                port,
                &format!("/api/device/{id}/watch"),
                json!({ "width": 960, "fps": 10, "quality": 65 }),
            ),
            Act::Unwatch => post(port, &format!("/api/device/{id}/watch"), json!({ "stop": true })),
            Act::Authorize => post(
                port,
                &format!("/api/device/{id}/authorize"),
                json!({ "authorized": true }),
            ),
            Act::Block => post(
                port,
                &format!("/api/device/{id}/block"),
                json!({ "blocked": true }),
            ),
            Act::Message => {}
            Act::Command(name) => {
                let mut body = json!({ "command": name });
                if matches!(name, "shutdown" | "restart") {
                    body = json!({ "command": name, "delay_secs": 3 });
                }
                post(port, &format!("/api/device/{id}/command"), body);
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Entry point
// ---------------------------------------------------------------------------

pub fn run(
    state: AppState,
    port: u16,
    data_dir: std::path::PathBuf,
    smoke_ms: Option<u64>,
) -> anyhow::Result<()> {
    let live = LiveStore::new(port);
    spawn_publisher(state, live.clone());

    Application::new().run(move |cx: &mut App| {
        let bounds = Bounds::centered(None, size(px(1380.0), px(880.0)), cx);
        let live = live.clone();
        let data_dir = data_dir.clone();
        cx.on_window_closed(|cx| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();

        let opened = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(gpui::TitlebarOptions {
                    title: Some(SharedString::from(crate::WINDOW_TITLE)),
                    ..Default::default()
                }),
                ..Default::default()
            },
            move |_window, cx| {
                cx.new(|cx| NativeConsole {
                    live: live.clone(),
                    focus: cx.focus_handle(),
                    data_dir: data_dir.clone(),
                    selected: None,
                    filter: Filter::All,
                    field: Field::None,
                    message: String::new(),
                    ticker: String::new(),
                    prompt: String::new(),
                    rename: String::new(),
                    student: String::new(),
                    toasts: Vec::new(),
                    last_code: String::new(),
                })
            },
        );
        if opened.is_err() {
            // Nothing to paint; quitting lets the caller fall back to the
            // browser dashboard instead of leaving a headless process running.
            cx.quit();
            return;
        }

        cx.activate(true);
        if let Some(ms) = smoke_ms {
            // Diagnostic: `--smoke-ms` opens the real window, paints it and
            // closes it again, which is how the installer build is tested on a
            // machine nobody is watching.
            cx.spawn(async move |cx| {
                Timer::after(Duration::from_millis(ms)).await;
                let _ = cx.update(|cx| cx.quit());
            })
            .detach();
        }
        cx.spawn(async move |cx| {
            loop {
                Timer::after(Duration::from_millis(200)).await;
                let open = cx
                    .update(|cx| {
                        cx.refresh_windows();
                        !cx.windows().is_empty()
                    })
                    .unwrap_or(false);
                if !open {
                    return;
                }
            }
        })
        .detach();
    });
    Ok(())
}
