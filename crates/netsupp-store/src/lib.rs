//! Where the program keeps what it must remember between two starts.
//!
//! SQLite is the real store: one file, write-ahead logging, a versioned
//! schema (`PRAGMA user_version`) and a test that closes and reopens the file.
//! `MemoryStore` stays because the tests of the other crates need a store
//! that touches no disk; it says in its own documentation that it forgets
//! everything when the process ends.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;

use rusqlite::Connection;
use thiserror::Error;

pub const SCHEMA_VERSION: i64 = 4;

#[derive(Debug, Error)]
pub enum StoreError {
    #[error("the stored value for {0} is damaged")]
    Poisoned(String),
    #[error("the database could not be read or written: {0}")]
    Sqlite(#[from] rusqlite::Error),
}

pub trait Store: Send + Sync {
    fn put(&self, key: &str, value: &str) -> Result<(), StoreError>;
    fn get(&self, key: &str) -> Result<Option<String>, StoreError>;
    fn remove(&self, key: &str) -> Result<Option<String>, StoreError>;
}

/// One classroom device, as the teacher's console remembers it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceRecord {
    pub device_id: String,
    pub name: String,
    pub role: String,
    pub authorized: bool,
    /// Hex Ed25519 key pinned on the first signed hello. Empty on a record
    /// written by an older build; the signed hello fills it on first contact.
    pub public_key: String,
    pub last_seen_ms: i64,
}

pub trait Devices: Send + Sync {
    fn upsert_device(&self, record: &DeviceRecord) -> Result<(), StoreError>;
    fn device(&self, device_id: &str) -> Result<Option<DeviceRecord>, StoreError>;
    fn devices(&self) -> Result<Vec<DeviceRecord>, StoreError>;
    fn touch(&self, device_id: &str, unix_ms: i64) -> Result<(), StoreError>;
    fn set_authorized(&self, device_id: &str, authorized: bool) -> Result<(), StoreError>;
}

/// One time a student was in the class: opened when the console accepts the
/// join, closed when the connection ends. `left_ms` stays empty while the
/// session is open or when the program was killed before it could close it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionRecord {
    pub id: i64,
    pub device_id: String,
    pub name: String,
    pub joined_ms: i64,
    pub left_ms: Option<i64>,
}

impl SessionRecord {
    /// How long this session lasted, counting an open one up to `now_ms`.
    pub fn minutes(&self, now_ms: i64) -> i64 {
        let left = self.left_ms.unwrap_or(now_ms).max(self.joined_ms);
        (left - self.joined_ms) / 60_000
    }
}

/// The machine facts a student's agent reported, kept apart from the device
/// row so an offline device still has an inventory the console can show.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DeviceInfoRecord {
    pub device_id: String,
    pub hostname: String,
    pub os: String,
    pub ip: String,
    pub user: String,
    pub room: String,
    pub battery_percent: Option<u8>,
    pub wifi_ssid: Option<String>,
    pub wifi_signal: Option<u8>,
    pub usb_count: Option<u8>,
    pub updated_ms: i64,
}

pub trait DeviceDetails: Send + Sync {
    fn upsert_info(&self, info: &DeviceInfoRecord) -> Result<(), StoreError>;
    fn info(&self, device_id: &str) -> Result<Option<DeviceInfoRecord>, StoreError>;
}

pub trait Attendance: Send + Sync {
    fn open_session(&self, device_id: &str, name: &str, joined_ms: i64) -> Result<i64, StoreError>;
    fn close_session(&self, id: i64, left_ms: i64) -> Result<(), StoreError>;
    fn sessions_since(
        &self,
        device_id: &str,
        since_ms: i64,
    ) -> Result<Vec<SessionRecord>, StoreError>;
    fn sessions_all(&self, since_ms: i64) -> Result<Vec<SessionRecord>, StoreError>;
    /// Close sessions a killed console left open. They are counted up to the
    /// next start instead of looking like an endless class.
    fn close_open_sessions(&self, left_ms: i64) -> Result<usize, StoreError>;
}

/// A store that lives only as long as the process. It is what the tests of
/// the other crates use; it writes nothing to disk and forgets everything.
#[derive(Debug, Default)]
pub struct MemoryStore {
    values: Mutex<HashMap<String, String>>,
}

impl MemoryStore {
    pub fn new() -> Self {
        Self::default()
    }
}

impl Store for MemoryStore {
    fn put(&self, key: &str, value: &str) -> Result<(), StoreError> {
        let mut values = self
            .values
            .lock()
            .map_err(|_| StoreError::Poisoned(key.to_string()))?;
        values.insert(key.to_string(), value.to_string());
        Ok(())
    }

    fn get(&self, key: &str) -> Result<Option<String>, StoreError> {
        let values = self
            .values
            .lock()
            .map_err(|_| StoreError::Poisoned(key.to_string()))?;
        Ok(values.get(key).cloned())
    }

    fn remove(&self, key: &str) -> Result<Option<String>, StoreError> {
        let mut values = self
            .values
            .lock()
            .map_err(|_| StoreError::Poisoned(key.to_string()))?;
        Ok(values.remove(key))
    }
}

/// The SQLite file the program actually uses.
#[derive(Debug)]
pub struct SqliteStore {
    connection: Mutex<Connection>,
}

impl SqliteStore {
    pub fn open(path: &Path) -> Result<Self, StoreError> {
        let connection = Connection::open(path)?;
        connection.pragma_update(None, "journal_mode", "wal")?;
        connection.pragma_update(None, "synchronous", "normal")?;
        connection.busy_timeout(std::time::Duration::from_secs(5))?;
        connection.execute_batch(
            "CREATE TABLE IF NOT EXISTS kv (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
             );
             CREATE TABLE IF NOT EXISTS devices (
                device_id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                role TEXT NOT NULL,
                authorized INTEGER NOT NULL,
                public_key TEXT NOT NULL DEFAULT '',
                last_seen_ms INTEGER NOT NULL
             );
             CREATE TABLE IF NOT EXISTS sessions (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                device_id TEXT NOT NULL,
                name TEXT NOT NULL,
                joined_ms INTEGER NOT NULL,
                left_ms INTEGER
             );
             CREATE INDEX IF NOT EXISTS sessions_by_device
                ON sessions (device_id, joined_ms);
             CREATE TABLE IF NOT EXISTS device_info (
                device_id TEXT PRIMARY KEY,
                hostname TEXT NOT NULL,
                os TEXT NOT NULL,
                ip TEXT NOT NULL,
                user TEXT NOT NULL,
                room TEXT NOT NULL,
                battery_percent INTEGER,
                wifi_ssid TEXT,
                wifi_signal INTEGER,
                usb_count INTEGER,
                updated_ms INTEGER NOT NULL
             );",
        )?;
        // The schema version is checked, so a newer file is refused instead
        // of being read with the wrong shape. Version 4 adds the pinned key.
        let version: i64 = connection.pragma_query_value(None, "user_version", |row| row.get(0))?;
        if version > SCHEMA_VERSION {
            return Err(rusqlite::Error::InvalidQuery.into());
        }
        let has_key: i64 = connection.query_row(
            "SELECT COUNT(*) FROM pragma_table_info('devices') WHERE name = 'public_key'",
            [],
            |row| row.get(0),
        )?;
        if has_key == 0 {
            connection.execute(
                "ALTER TABLE devices ADD COLUMN public_key TEXT NOT NULL DEFAULT ''",
                [],
            )?;
        }
        connection.pragma_update(None, "user_version", SCHEMA_VERSION)?;
        Ok(Self {
            connection: Mutex::new(connection),
        })
    }

    fn connection(&self, at: &str) -> Result<std::sync::MutexGuard<'_, Connection>, StoreError> {
        self.connection
            .lock()
            .map_err(|_| StoreError::Poisoned(at.to_string()))
    }
}

impl Store for SqliteStore {
    fn put(&self, key: &str, value: &str) -> Result<(), StoreError> {
        let connection = self.connection(key)?;
        connection.execute(
            "INSERT INTO kv (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            (key, value),
        )?;
        Ok(())
    }

    fn get(&self, key: &str) -> Result<Option<String>, StoreError> {
        let connection = self.connection(key)?;
        let mut statement = connection.prepare("SELECT value FROM kv WHERE key = ?1")?;
        let mut rows = statement.query([key])?;
        match rows.next()? {
            Some(row) => Ok(Some(row.get(0)?)),
            None => Ok(None),
        }
    }

    fn remove(&self, key: &str) -> Result<Option<String>, StoreError> {
        let previous = self.get(key)?;
        if previous.is_some() {
            let connection = self.connection(key)?;
            connection.execute("DELETE FROM kv WHERE key = ?1", [key])?;
        }
        Ok(previous)
    }
}

impl Devices for SqliteStore {
    fn upsert_device(&self, record: &DeviceRecord) -> Result<(), StoreError> {
        let connection = self.connection(&record.device_id)?;
        connection.execute(
            "INSERT INTO devices (device_id, name, role, authorized, public_key, last_seen_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(device_id) DO UPDATE SET
                name = excluded.name,
                role = excluded.role,
                authorized = excluded.authorized,
                public_key = CASE WHEN excluded.public_key = '' THEN devices.public_key ELSE excluded.public_key END,
                last_seen_ms = excluded.last_seen_ms",
            (
                &record.device_id,
                &record.name,
                &record.role,
                i64::from(record.authorized),
                &record.public_key,
                record.last_seen_ms,
            ),
        )?;
        Ok(())
    }

    fn device(&self, device_id: &str) -> Result<Option<DeviceRecord>, StoreError> {
        let connection = self.connection(device_id)?;
        let mut statement = connection.prepare(
            "SELECT device_id, name, role, authorized, public_key, last_seen_ms
             FROM devices WHERE device_id = ?1",
        )?;
        let mut rows = statement.query([device_id])?;
        match rows.next()? {
            Some(row) => Ok(Some(DeviceRecord {
                device_id: row.get(0)?,
                name: row.get(1)?,
                role: row.get(2)?,
                authorized: row.get::<_, i64>(3)? != 0,
                public_key: row.get(4)?,
                last_seen_ms: row.get(5)?,
            })),
            None => Ok(None),
        }
    }

    fn devices(&self) -> Result<Vec<DeviceRecord>, StoreError> {
        let connection = self.connection("devices")?;
        let mut statement = connection.prepare(
            "SELECT device_id, name, role, authorized, public_key, last_seen_ms
             FROM devices ORDER BY name, device_id",
        )?;
        let rows = statement.query_map([], |row| {
            Ok(DeviceRecord {
                device_id: row.get(0)?,
                name: row.get(1)?,
                role: row.get(2)?,
                authorized: row.get::<_, i64>(3)? != 0,
                public_key: row.get(4)?,
                last_seen_ms: row.get(5)?,
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    fn touch(&self, device_id: &str, unix_ms: i64) -> Result<(), StoreError> {
        let connection = self.connection(device_id)?;
        connection.execute(
            "UPDATE devices SET last_seen_ms = ?2 WHERE device_id = ?1",
            (device_id, unix_ms),
        )?;
        Ok(())
    }

    fn set_authorized(&self, device_id: &str, authorized: bool) -> Result<(), StoreError> {
        let connection = self.connection(device_id)?;
        connection.execute(
            "UPDATE devices SET authorized = ?2 WHERE device_id = ?1",
            (device_id, i64::from(authorized)),
        )?;
        Ok(())
    }
}

impl DeviceDetails for SqliteStore {
    fn upsert_info(&self, info: &DeviceInfoRecord) -> Result<(), StoreError> {
        let connection = self.connection(&info.device_id)?;
        connection.execute(
            "INSERT INTO device_info (
                device_id, hostname, os, ip, user, room, battery_percent,
                wifi_ssid, wifi_signal, usb_count, updated_ms
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
             ON CONFLICT(device_id) DO UPDATE SET
                hostname = excluded.hostname,
                os = excluded.os,
                ip = excluded.ip,
                user = excluded.user,
                room = excluded.room,
                battery_percent = excluded.battery_percent,
                wifi_ssid = excluded.wifi_ssid,
                wifi_signal = excluded.wifi_signal,
                usb_count = excluded.usb_count,
                updated_ms = excluded.updated_ms",
            (
                &info.device_id,
                &info.hostname,
                &info.os,
                &info.ip,
                &info.user,
                &info.room,
                info.battery_percent.map(i64::from),
                info.wifi_ssid.as_deref(),
                info.wifi_signal.map(i64::from),
                info.usb_count.map(i64::from),
                info.updated_ms,
            ),
        )?;
        Ok(())
    }

    fn info(&self, device_id: &str) -> Result<Option<DeviceInfoRecord>, StoreError> {
        let connection = self.connection(device_id)?;
        let mut statement = connection.prepare(
            "SELECT device_id, hostname, os, ip, user, room, battery_percent,
                    wifi_ssid, wifi_signal, usb_count, updated_ms
             FROM device_info WHERE device_id = ?1",
        )?;
        let mut rows = statement.query([device_id])?;
        match rows.next()? {
            Some(row) => Ok(Some(DeviceInfoRecord {
                device_id: row.get(0)?,
                hostname: row.get(1)?,
                os: row.get(2)?,
                ip: row.get(3)?,
                user: row.get(4)?,
                room: row.get(5)?,
                battery_percent: row.get::<_, Option<i64>>(6)?.map(|value| value as u8),
                wifi_ssid: row.get(7)?,
                wifi_signal: row.get::<_, Option<i64>>(8)?.map(|value| value as u8),
                usb_count: row.get::<_, Option<i64>>(9)?.map(|value| value as u8),
                updated_ms: row.get(10)?,
            })),
            None => Ok(None),
        }
    }
}

impl Attendance for SqliteStore {
    fn open_session(&self, device_id: &str, name: &str, joined_ms: i64) -> Result<i64, StoreError> {
        let connection = self.connection(device_id)?;
        connection.execute(
            "INSERT INTO sessions (device_id, name, joined_ms, left_ms)
             VALUES (?1, ?2, ?3, NULL)",
            (device_id, name, joined_ms),
        )?;
        Ok(connection.last_insert_rowid())
    }

    fn close_session(&self, id: i64, left_ms: i64) -> Result<(), StoreError> {
        let connection = self.connection("sessions")?;
        connection.execute(
            "UPDATE sessions SET left_ms = ?2 WHERE id = ?1 AND left_ms IS NULL",
            (id, left_ms),
        )?;
        Ok(())
    }

    fn sessions_since(
        &self,
        device_id: &str,
        since_ms: i64,
    ) -> Result<Vec<SessionRecord>, StoreError> {
        let connection = self.connection(device_id)?;
        let mut statement = connection.prepare(
            "SELECT id, device_id, name, joined_ms, left_ms FROM sessions
             WHERE device_id = ?1 AND joined_ms >= ?2 ORDER BY joined_ms, id",
        )?;
        let rows = statement.query_map((device_id, since_ms), row_from_session)?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    fn sessions_all(&self, since_ms: i64) -> Result<Vec<SessionRecord>, StoreError> {
        let connection = self.connection("sessions")?;
        let mut statement = connection.prepare(
            "SELECT id, device_id, name, joined_ms, left_ms FROM sessions
             WHERE joined_ms >= ?1 ORDER BY joined_ms, id",
        )?;
        let rows = statement.query_map([since_ms], row_from_session)?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    fn close_open_sessions(&self, left_ms: i64) -> Result<usize, StoreError> {
        let connection = self.connection("sessions")?;
        Ok(connection.execute(
            "UPDATE sessions SET left_ms = ?1 WHERE left_ms IS NULL",
            [left_ms],
        )?)
    }
}

fn row_from_session(row: &rusqlite::Row<'_>) -> rusqlite::Result<SessionRecord> {
    Ok(SessionRecord {
        id: row.get(0)?,
        device_id: row.get(1)?,
        name: row.get(2)?,
        joined_ms: row.get(3)?,
        left_ms: row.get(4)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    static NEXT: AtomicU32 = AtomicU32::new(0);

    fn temp_path(name: &str) -> std::path::PathBuf {
        let unique = NEXT.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir().join(format!(
            "netsupp-store-{}-{unique}-{name}.db",
            std::process::id()
        ))
    }

    fn record(id: &str, authorized: bool) -> DeviceRecord {
        DeviceRecord {
            device_id: id.to_string(),
            name: "کلاس ۱۰۲".to_string(),
            role: "student".to_string(),
            authorized,
            public_key: "".to_string(),
            last_seen_ms: 1,
        }
    }

    #[test]
    fn a_setting_survives_closing_the_file() {
        let path = temp_path("kv");
        {
            let store = SqliteStore::open(&path).expect("a writable folder");
            store.put("class_code", "ABC123").expect("a writable file");
            assert_eq!(
                store.get("class_code").expect("a readable file"),
                Some("ABC123".to_string())
            );
        }
        let store = SqliteStore::open(&path).expect("the same file");
        assert_eq!(
            store.get("class_code").expect("a readable file"),
            Some("ABC123".to_string())
        );
    }

    #[test]
    fn a_device_survives_and_is_updated() {
        let path = temp_path("devices");
        let store = SqliteStore::open(&path).expect("a writable folder");
        store.upsert_device(&record("ab", false)).expect("a device");
        store.upsert_device(&record("ab", true)).expect("a device");
        let devices = store.devices().expect("a device list");
        assert_eq!(devices.len(), 1);
        assert!(devices[0].authorized);
        store.touch("ab", 77).expect("a device");
        assert_eq!(
            store
                .device("ab")
                .expect("a device")
                .map(|d| d.last_seen_ms),
            Some(77)
        );
    }

    #[test]
    fn a_device_inventory_survives_and_is_updated() {
        let path = temp_path("inventory");
        let store = SqliteStore::open(&path).expect("a writable folder");
        let info = DeviceInfoRecord {
            device_id: "ab".to_string(),
            hostname: "PC-01".to_string(),
            os: "Windows 11 build 26300".to_string(),
            ip: "192.168.1.20".to_string(),
            user: "LAB\\student".to_string(),
            room: "آزمایشگاه ۳".to_string(),
            battery_percent: Some(80),
            wifi_ssid: Some("NMS".to_string()),
            wifi_signal: Some(70),
            usb_count: Some(2),
            updated_ms: 5,
        };
        store.upsert_info(&info).expect("an inventory");
        let mut newer = info.clone();
        newer.battery_percent = Some(79);
        newer.updated_ms = 9;
        store.upsert_info(&newer).expect("an update");
        let loaded = store
            .info("ab")
            .expect("a readable file")
            .expect("an inventory");
        assert_eq!(loaded.battery_percent, Some(79));
        assert_eq!(loaded.updated_ms, 9);
        assert_eq!(loaded.room, "آزمایشگاه ۳");
        assert_eq!(store.info("missing").expect("a readable file"), None);
    }

    #[test]
    fn a_missing_device_is_none() {
        let path = temp_path("missing");
        let store = SqliteStore::open(&path).expect("a writable folder");
        assert_eq!(store.device("nope").expect("a readable file"), None);
        assert!(store.devices().expect("a readable file").is_empty());
    }

    #[test]
    fn a_session_opens_and_closes_with_its_device() {
        let path = temp_path("sessions");
        let store = SqliteStore::open(&path).expect("a writable folder");
        let first = store
            .open_session("ab", "کلاس ۱۰۲", 1_000)
            .expect("a session");
        let second = store
            .open_session("ab", "کلاس ۱۰۲", 2_000)
            .expect("a session");
        store.close_session(first, 61_000).expect("a close");
        store
            .close_session(first, 99_000)
            .expect("a second close is harmless");
        let sessions = store.sessions_since("ab", 0).expect("a session list");
        assert_eq!(sessions.len(), 2);
        assert_eq!(sessions[0].minutes(0), 1);
        assert_eq!(sessions[1].left_ms, None);
        assert_eq!(sessions[1].minutes(62_000), 1);
        assert!(sessions.iter().any(|session| session.id == second));
        assert!(store.sessions_all(0).expect("the whole list").len() == 2);
        assert!(
            store
                .sessions_since("other", 0)
                .expect("another device")
                .is_empty()
        );
    }

    #[test]
    fn a_session_survives_closing_the_file() {
        let path = temp_path("session-file");
        let (id, joined) = {
            let store = SqliteStore::open(&path).expect("a writable folder");
            let id = store
                .open_session("ab", "کلاس ۱۰۲", 5_000)
                .expect("a session");
            (id, 5_000)
        };
        let store = SqliteStore::open(&path).expect("the same file");
        let sessions = store.sessions_since("ab", 0).expect("a session list");
        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[0].id, id);
        assert_eq!(sessions[0].joined_ms, joined);
    }

    #[test]
    fn the_schema_version_is_current() {
        let path = temp_path("schema");
        let store = SqliteStore::open(&path).expect("a writable folder");
        let connection = store.connection("schema").expect("a readable file");
        let version: i64 = connection
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .expect("a version");
        assert_eq!(version, SCHEMA_VERSION);
    }
}
