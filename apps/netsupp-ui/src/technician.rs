//! What the technician's window can say about this computer without admin
//! rights: the inventory the same collector gives a student, the program's
//! version, where its data lives and whether the audit chain is intact.
//!
//! The school-wide technician console is a later phase. This one is honest
//! about being local and still useful: it is the first thing a technician
//! opens on a machine that will not join a class.

use netsupp_audit::AuditFile;
use netsupp_core::version::AboutInfo;
use netsupp_store::{Devices, SqliteStore};
use serde::Serialize;

#[derive(Debug, Serialize)]
pub struct TechnicianView {
    version: String,
    build: String,
    data_dir: String,
    hostname: String,
    os: String,
    ip: String,
    user: String,
    room: String,
    battery_percent: Option<u8>,
    wifi_ssid: Option<String>,
    wifi_signal: Option<u8>,
    usb_count: Option<u8>,
    audit: String,
    devices: usize,
}

#[tauri::command]
pub fn technician_state() -> TechnicianView {
    let settings = crate::load();
    let inventory = netsupp_inventory::collect(&settings.display_name, &settings.room);
    let about = AboutInfo::official();
    let audit_path = settings.data_dir.join("audit.jsonl");
    let audit = if audit_path.exists() {
        match AuditFile::open(&audit_path) {
            Ok(trail) => match trail.verify() {
                Ok(entries) => format!("سالم ({entries} رویداد)"),
                Err(err) => format!("شکسته: {err}"),
            },
            Err(err) => format!("خوانده نشد: {err}"),
        }
    } else {
        "هنوز رویدادی ثبت نشده".to_string()
    };
    let devices = SqliteStore::open(&settings.data_dir.join("console.db"))
        .ok()
        .and_then(|store| store.devices().ok())
        .map(|devices| devices.len())
        .unwrap_or(0);
    TechnicianView {
        version: about.version.to_string(),
        build: about.build.to_string(),
        data_dir: settings.data_dir.display().to_string(),
        hostname: inventory.hostname,
        os: inventory.os,
        ip: inventory.ip,
        user: inventory.user,
        room: inventory.room,
        battery_percent: inventory.battery_percent,
        wifi_ssid: inventory.wifi_ssid,
        wifi_signal: inventory.wifi_signal,
        usb_count: inventory.usb_count,
        audit,
        devices,
    }
}
