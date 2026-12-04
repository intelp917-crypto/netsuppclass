//! Local persistence (SQLite).
//!
//! One database per installation: the console keeps classrooms, devices and
//! settings; the agent keeps its session history. Everything is local — no
//! classroom feature depends on a server, and nothing leaves the LAN.
//!
//! SQLite is used with:
//! * WAL journaling and `synchronous=NORMAL` (crash-safe, no fsync per write);
//! * a single connection behind a `Mutex` — the access pattern is dozens of
//!   tiny queries per second, far below what a pool would be worth;
//! * prepared statements and bound parameters everywhere (no string-built SQL).

use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

/// Current schema. Version 2 adds remote-control session metadata and the file
/// transfer journal (Phase 5); version 3 adds classroom interactions (Phase 6A);
/// version 4 adds programming assignment runs and their hand-ins (Phase 9B);
/// version 5 adds lesson sessions and their event timeline (M1).
/// Every step is applied in order so an existing classroom database is upgraded
/// in place, never recreated.
pub const SCHEMA_VERSION: i64 = 5;

#[derive(Debug, thiserror::Error)]
pub enum StorageError {
    #[error("Database error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("Unsupported database version: {0}")]
    UnsupportedSchema(i64),
}

pub type Result<T> = std::result::Result<T, StorageError>;

/// One assignment run: the teacher's clock for one exercise (Phase 9B).
#[derive(Debug, Clone, PartialEq)]
pub struct AssignmentRunRow {
    pub id: i64,
    pub title: String,
    pub language: String,
    pub duration_secs: u32,
    pub started_ms: i64,
    pub closed_ms: Option<i64>,
}

/// One hand-in with its place in the run.
#[derive(Debug, Clone, PartialEq)]
pub struct AssignmentSubmissionRow {
    pub device_id: String,
    pub submitted_ms: i64,
    pub rank: u32,
}

/// One lesson session (M1). `ended_ms` is `None` while it is open.
#[derive(Debug, Clone, PartialEq)]
pub struct LessonRow {
    pub id: i64,
    pub title: String,
    pub note: String,
    pub started_ms: i64,
    pub ended_ms: Option<i64>,
}

/// One event inside a lesson. `device_id` is `None` for class-wide events.
#[derive(Debug, Clone, PartialEq)]
pub struct LessonEventRow {
    pub id: i64,
    pub kind: String,
    pub device_id: Option<String>,
    pub ts_ms: i64,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceRecord {
    pub device_id: String,
    pub display_name: String,
    pub public_key: Option<Vec<u8>>,
    pub os_name: String,
    pub os_build: u32,
    pub arch: String,
    pub profile: String,
    pub authorized: bool,
    pub blocked: bool,
    pub classroom_id: Option<i64>,
    pub student_name: Option<String>,
    pub last_ip: Option<String>,
    pub last_seen: Option<i64>,
    pub agent_version: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
}

/// Fields refreshed by every discovery announcement. Authorisation flags are
/// deliberately absent: a device can never authorise itself by announcing.
#[derive(Debug, Clone)]
pub struct DiscoveryRecord<'a> {
    pub device_id: &'a str,
    pub display_name: &'a str,
    pub os_name: &'a str,
    pub os_build: u32,
    pub arch: &'a str,
    pub profile: &'a str,
    pub last_ip: Option<&'a str>,
    pub last_seen: i64,
    pub agent_version: &'a str,
}

/// One row of the transfer journal. Used by the console so a completed or failed
/// delivery survives a restart; the file itself never lives in SQLite.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TransferRecord {
    pub id: String,
    pub device_id: String,
    pub direction: String,
    pub name: String,
    pub size_bytes: i64,
    pub sha256: Option<String>,
    pub state: String,
    pub created_at: i64,
    pub updated_at: i64,
}

/// A file waiting for a device that was offline when the teacher sent it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QueuedDelivery {
    pub id: String,
    pub device_id: String,
    pub name: String,
    pub size_bytes: u64,
}

/// One classroom interaction (poll, quiz, pulse or hand request) as stored by
/// the console. Responses live in `interaction_responses`, so the same device can
/// answer each request exactly once.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InteractionRecord {
    pub id: i64,
    pub kind: String,
    pub prompt: String,
    pub options: Vec<String>,
    pub anonymous: bool,
    pub correct: Option<u8>,
    pub revision: u64,
    pub sent_ms: u64,
    pub started_at: i64,
    pub closed_at: Option<i64>,
    /// Devices the request went out to (offline devices included).
    pub invited: usize,
    /// Devices that have actually been handed the request.
    pub sent: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InteractionResponseRecord {
    pub device_id: String,
    pub choice: Option<u8>,
    pub text: String,
    pub latency_ms: u32,
    pub ts: i64,
}

pub struct ClassroomRecord {
    pub id: i64,
    pub name: String,
    pub description: String,
    pub created_at: i64,
}

pub struct Store {
    conn: Mutex<Connection>,
}

/// Whether `table` already has `column`. SQLite has no `ADD COLUMN IF NOT
/// EXISTS`, and migrations must be safe to re-run after an interrupted start.
fn has_column(conn: &Connection, table: &str, column: &str) -> Result<bool> {
    let mut stmt = conn.prepare(&format!("PRAGMA table_info({table})"))?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        let name: String = row.get(1)?;
        if name == column {
            return Ok(true);
        }
    }
    Ok(false)
}

impl Store {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        if let Some(parent) = path.as_ref().parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(path)?;
        Self::configure(&conn)?;
        let store = Self {
            conn: Mutex::new(conn),
        };
        store.migrate()?;
        Ok(store)
    }

    pub fn open_memory() -> Result<Self> {
        let conn = Connection::open_in_memory()?;
        let store = Self {
            conn: Mutex::new(conn),
        };
        store.migrate()?;
        Ok(store)
    }

    fn configure(conn: &Connection) -> Result<()> {
        conn.busy_timeout(Duration::from_secs(5))?;
        // WAL is not available for in-memory databases; ignore the error there.
        let _ = conn.pragma_update(None, "journal_mode", "WAL");
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        Ok(())
    }

    fn migrate(&self) -> Result<()> {
        let conn = self.conn.lock().expect("storage lock poisoned");
        // Step 0: the version-1 baseline. `IF NOT EXISTS` keeps a fresh install
        // and an old install on the same code path.
        conn.execute_batch(
            r#"
            CREATE TABLE IF NOT EXISTS meta (
                key   TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS classrooms (
                id          INTEGER PRIMARY KEY AUTOINCREMENT,
                name        TEXT NOT NULL UNIQUE,
                description TEXT NOT NULL DEFAULT '',
                created_at  INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS devices (
                device_id     TEXT PRIMARY KEY,
                display_name  TEXT NOT NULL,
                public_key    BLOB,
                os_name       TEXT NOT NULL DEFAULT '',
                os_build      INTEGER NOT NULL DEFAULT 0,
                arch          TEXT NOT NULL DEFAULT '',
                profile       TEXT NOT NULL DEFAULT 'modern',
                authorized    INTEGER NOT NULL DEFAULT 0,
                blocked       INTEGER NOT NULL DEFAULT 0,
                classroom_id  INTEGER REFERENCES classrooms(id) ON DELETE SET NULL,
                student_name  TEXT,
                last_ip       TEXT,
                last_seen     INTEGER,
                agent_version TEXT,
                created_at    INTEGER NOT NULL,
                updated_at    INTEGER NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_devices_classroom ON devices(classroom_id);
            CREATE TABLE IF NOT EXISTS sessions (
                id         INTEGER PRIMARY KEY AUTOINCREMENT,
                device_id  TEXT NOT NULL,
                actor      TEXT NOT NULL DEFAULT '',
                started_at INTEGER NOT NULL,
                ended_at   INTEGER
            );
            CREATE TABLE IF NOT EXISTS settings (
                key   TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );
            "#,
        )?;

        let current: i64 = {
            let value: Option<String> = conn
                .query_row("SELECT value FROM meta WHERE key = 'schema_version'", [], |row| {
                    row.get(0)
                })
                .optional()?;
            value.and_then(|v| v.parse().ok()).unwrap_or(0)
        };
        if current > SCHEMA_VERSION {
            return Err(StorageError::UnsupportedSchema(current));
        }

        // Step 1 -> 2: remote-control mode and the transfer journal.
        if current < 2 {
            if !has_column(&conn, "sessions", "mode")? {
                conn.execute_batch(
                    "ALTER TABLE sessions ADD COLUMN mode TEXT NOT NULL DEFAULT 'view'",
                )?;
            }
            conn.execute_batch(
                r#"
                CREATE TABLE IF NOT EXISTS transfers (
                    id          TEXT PRIMARY KEY,
                    device_id   TEXT NOT NULL,
                    direction   TEXT NOT NULL,
                    name        TEXT NOT NULL,
                    size_bytes  INTEGER NOT NULL DEFAULT 0,
                    sha256      TEXT,
                    state       TEXT NOT NULL DEFAULT 'pending',
                    created_at  INTEGER NOT NULL,
                    updated_at  INTEGER NOT NULL
                );
                CREATE INDEX IF NOT EXISTS idx_transfers_device ON transfers(device_id);
                CREATE TABLE IF NOT EXISTS transfer_chunks (
                    transfer_id TEXT NOT NULL REFERENCES transfers(id) ON DELETE CASCADE,
                    idx         INTEGER NOT NULL,
                    crc32       INTEGER NOT NULL,
                    PRIMARY KEY (transfer_id, idx)
                );
                "#,
            )?;
        }

        // Step 2 -> 3: classroom interaction (Phase 6A).
        if current < 3 {
            conn.execute_batch(
                r#"
                CREATE TABLE IF NOT EXISTS interactions (
                    id          INTEGER PRIMARY KEY AUTOINCREMENT,
                    kind        TEXT NOT NULL,
                    prompt      TEXT NOT NULL,
                    options     TEXT NOT NULL DEFAULT '[]',
                    anonymous   INTEGER NOT NULL DEFAULT 0,
                    correct     INTEGER,
                    revision    INTEGER NOT NULL DEFAULT 0,
                    sent_ms     INTEGER NOT NULL DEFAULT 0,
                    started_at  INTEGER NOT NULL,
                    closed_at   INTEGER
                );
                CREATE TABLE IF NOT EXISTS interaction_targets (
                    interaction_id INTEGER NOT NULL REFERENCES interactions(id) ON DELETE CASCADE,
                    device_id      TEXT NOT NULL,
                    sent_at        INTEGER,
                    PRIMARY KEY (interaction_id, device_id)
                );
                CREATE TABLE IF NOT EXISTS interaction_responses (
                    interaction_id INTEGER NOT NULL REFERENCES interactions(id) ON DELETE CASCADE,
                    device_id      TEXT NOT NULL,
                    choice         INTEGER,
                    text           TEXT NOT NULL DEFAULT '',
                    latency_ms     INTEGER NOT NULL DEFAULT 0,
                    ts             INTEGER NOT NULL,
                    PRIMARY KEY (interaction_id, device_id)
                );
                "#,
            )?;
        }

        // Step 3 -> 4: programming assignments (Phase 9B).
        if current < 4 {
            conn.execute_batch(
                r#"
                CREATE TABLE IF NOT EXISTS assignment_runs (
                    id            INTEGER PRIMARY KEY AUTOINCREMENT,
                    title         TEXT NOT NULL,
                    language      TEXT NOT NULL,
                    duration_secs INTEGER NOT NULL,
                    started_ms    INTEGER NOT NULL,
                    closed_ms     INTEGER
                );
                CREATE TABLE IF NOT EXISTS assignment_submissions (
                    run_id       INTEGER NOT NULL REFERENCES assignment_runs(id) ON DELETE CASCADE,
                    device_id    TEXT NOT NULL,
                    submitted_ms INTEGER NOT NULL,
                    PRIMARY KEY (run_id, device_id)
                );
                "#,
            )?;
        }

        // Step 4 -> 5: lesson sessions (M1). One row per lesson, one per event.
        if current < 5 {
            conn.execute_batch(
                r#"
                CREATE TABLE IF NOT EXISTS lessons (
                    id         INTEGER PRIMARY KEY AUTOINCREMENT,
                    title      TEXT NOT NULL,
                    note       TEXT NOT NULL DEFAULT '',
                    started_ms INTEGER NOT NULL,
                    ended_ms   INTEGER
                );
                CREATE TABLE IF NOT EXISTS lesson_events (
                    id        INTEGER PRIMARY KEY AUTOINCREMENT,
                    lesson_id INTEGER NOT NULL REFERENCES lessons(id) ON DELETE CASCADE,
                    kind      TEXT NOT NULL,
                    device_id TEXT,
                    ts_ms     INTEGER NOT NULL,
                    detail    TEXT NOT NULL DEFAULT ''
                );
                CREATE INDEX IF NOT EXISTS idx_lesson_events_lesson
                    ON lesson_events(lesson_id, ts_ms);
                "#,
            )?;
        }

        conn.execute(
            "INSERT INTO meta(key, value) VALUES('schema_version', ?1)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![SCHEMA_VERSION.to_string()],
        )?;
        Ok(())
    }

    pub fn begin_transfer(
        &self,
        id: &str,
        device_id: &str,
        direction: &str,
        name: &str,
        size_bytes: u64,
    ) -> Result<()> {
        let conn = self.conn.lock().expect("storage lock poisoned");
        let now = netsupp_core::jalali::unix_seconds_now();
        conn.execute(
            r#"INSERT INTO transfers (id, device_id, direction, name, size_bytes, state, created_at, updated_at)
               VALUES (?1, ?2, ?3, ?4, ?5, 'sending', ?6, ?6)
               ON CONFLICT(id) DO UPDATE SET state = 'sending', updated_at = excluded.updated_at"#,
            params![id, device_id, direction, name, size_bytes as i64, now],
        )?;
        Ok(())
    }

    /// Insert a delivery that should start as soon as the device connects.
    pub fn queue_transfer(
        &self,
        id: &str,
        device_id: &str,
        name: &str,
        size_bytes: u64,
    ) -> Result<()> {
        let conn = self.conn.lock().expect("storage lock poisoned");
        let now = netsupp_core::jalali::unix_seconds_now();
        conn.execute(
            r#"INSERT INTO transfers (id, device_id, direction, name, size_bytes, state, created_at, updated_at)
               VALUES (?1, ?2, 'agent', ?3, ?4, 'queued', ?5, ?5)
               ON CONFLICT(id) DO UPDATE SET state = 'queued', updated_at = excluded.updated_at"#,
            params![id, device_id, name, size_bytes as i64, now],
        )?;
        Ok(())
    }

    /// Oldest queued delivery for one device, if any.
    pub fn pending_transfers(&self, device_id: &str) -> Result<Vec<QueuedDelivery>> {
        let conn = self.conn.lock().expect("storage lock poisoned");
        let mut stmt = conn.prepare(
            "SELECT id, device_id, name, size_bytes FROM transfers
             WHERE device_id = ?1 AND state = 'queued' ORDER BY created_at ASC",
        )?;
        let rows = stmt.query_map(params![device_id], |row| {
            Ok(QueuedDelivery {
                id: row.get(0)?,
                device_id: row.get(1)?,
                name: row.get(2)?,
                size_bytes: row.get::<_, i64>(3)?.max(0) as u64,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn finish_transfer(&self, id: &str, state: &str, sha256: Option<&str>) -> Result<()> {
        let conn = self.conn.lock().expect("storage lock poisoned");
        conn.execute(
            "UPDATE transfers SET state = ?2, sha256 = ?3, updated_at = ?4 WHERE id = ?1",
            params![id, state, sha256, netsupp_core::jalali::unix_seconds_now()],
        )?;
        Ok(())
    }

    pub fn transfers_for(&self, device_id: &str, limit: usize) -> Result<Vec<TransferRecord>> {
        let conn = self.conn.lock().expect("storage lock poisoned");
        let mut stmt = conn.prepare(
            "SELECT id, device_id, direction, name, size_bytes, sha256, state, created_at, updated_at
             FROM transfers WHERE device_id = ?1 ORDER BY created_at DESC LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![device_id, limit as i64], |row| {
            Ok(TransferRecord {
                id: row.get(0)?,
                device_id: row.get(1)?,
                direction: row.get(2)?,
                name: row.get(3)?,
                size_bytes: row.get(4)?,
                sha256: row.get(5)?,
                state: row.get(6)?,
                created_at: row.get(7)?,
                updated_at: row.get(8)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    // -- classroom interaction (Phase 6A) -------------------------------

    /// Start an interaction and close any older open one. `targets` are the
    /// devices expected to answer; offline devices are queued, not rejected.
    pub fn start_interaction(
        &self,
        kind: &str,
        prompt: &str,
        options: &[String],
        anonymous: bool,
        correct: Option<u8>,
        revision: u64,
        sent_ms: u64,
        targets: &[String],
    ) -> Result<i64> {
        let mut conn = self.conn.lock().expect("storage lock poisoned");
        let tx = conn.transaction()?;
        tx.execute(
            "UPDATE interactions SET closed_at = ?1 WHERE closed_at IS NULL",
            params![now()],
        )?;
        let options_json = serde_json::to_string(options).unwrap_or_else(|_| "[]".into());
        tx.execute(
            "INSERT INTO interactions (kind, prompt, options, anonymous, correct, revision, sent_ms, started_at)\n             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                kind,
                prompt,
                options_json,
                anonymous as i64,
                correct.map(i64::from),
                revision as i64,
                sent_ms as i64,
                now()
            ],
        )?;
        let id = tx.last_insert_rowid();
        for device in targets {
            tx.execute(
                "INSERT OR IGNORE INTO interaction_targets (interaction_id, device_id) VALUES (?1, ?2)",
                params![id, device],
            )?;
        }
        tx.commit()?;
        Ok(id)
    }

    /// Close the newest open interaction; returns its id (if any).
    pub fn close_interaction(&self) -> Result<Option<i64>> {
        let conn = self.conn.lock().expect("storage lock poisoned");
        let open: Option<i64> = conn
            .query_row(
                "SELECT id FROM interactions WHERE closed_at IS NULL ORDER BY id DESC LIMIT 1",
                [],
                |row| row.get(0),
            )
            .optional()?;
        if let Some(id) = open {
            conn.execute(
                "UPDATE interactions SET closed_at = ?2 WHERE id = ?1",
                params![id, now()],
            )?;
        }
        Ok(open)
    }

    pub fn mark_interaction_sent(&self, id: i64, device_id: &str) -> Result<()> {
        let conn = self.conn.lock().expect("storage lock poisoned");
        conn.execute(
            "UPDATE interaction_targets SET sent_at = ?3 WHERE interaction_id = ?1 AND device_id = ?2",
            params![id, device_id, now()],
        )?;
        Ok(())
    }

    pub fn open_interaction(&self) -> Result<Option<InteractionRecord>> {
        let conn = self.conn.lock().expect("storage lock poisoned");
        conn.query_row(
            &format!("{INTERACTION_SELECT} WHERE i.closed_at IS NULL ORDER BY i.id DESC LIMIT 1"),
            [],
            row_to_interaction,
        )
        .optional()
        .map_err(Into::into)
    }

    pub fn latest_interaction(&self) -> Result<Option<InteractionRecord>> {
        let conn = self.conn.lock().expect("storage lock poisoned");
        conn.query_row(
            &format!("{INTERACTION_SELECT} ORDER BY i.id DESC LIMIT 1"),
            [],
            row_to_interaction,
        )
        .optional()
        .map_err(Into::into)
    }

    pub fn interaction(&self, id: i64) -> Result<Option<InteractionRecord>> {
        let conn = self.conn.lock().expect("storage lock poisoned");
        conn.query_row(
            &format!("{INTERACTION_SELECT} WHERE i.id = ?1"),
            params![id],
            row_to_interaction,
        )
        .optional()
        .map_err(Into::into)
    }

    /// Open interactions this device still has to answer (offline queue).
    pub fn open_interactions_for(&self, device_id: &str) -> Result<Vec<InteractionRecord>> {
        let conn = self.conn.lock().expect("storage lock poisoned");
        let mut stmt = conn.prepare(&format!(
            "{INTERACTION_SELECT} WHERE i.closed_at IS NULL AND EXISTS (\n                 SELECT 1 FROM interaction_targets t\n                 WHERE t.interaction_id = i.id AND t.device_id = ?1)\n             AND NOT EXISTS (\n                 SELECT 1 FROM interaction_responses r\n                 WHERE r.interaction_id = i.id AND r.device_id = ?1)\n             ORDER BY i.id ASC"
        ))?;
        let rows = stmt
            .query_map(params![device_id], row_to_interaction)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// Start one assignment run. The console decides the clock; the store keeps
    /// it so a restart does not forget which class run is open.
    pub fn assignment_start(
        &self,
        title: &str,
        language: &str,
        duration_secs: u32,
        started_ms: i64,
    ) -> Result<i64> {
        let conn = self.conn.lock().expect("storage lock poisoned");
        conn.execute(
            "INSERT INTO assignment_runs (title, language, duration_secs, started_ms)\n             VALUES (?1, ?2, ?3, ?4)",
            params![title, language, i64::from(duration_secs), started_ms],
        )?;
        Ok(conn.last_insert_rowid())
    }

    pub fn assignment_close(&self, run_id: i64, closed_ms: i64) -> Result<()> {
        let conn = self.conn.lock().expect("storage lock poisoned");
        conn.execute(
            "UPDATE assignment_runs SET closed_ms = ?2 WHERE id = ?1 AND closed_ms IS NULL",
            params![run_id, closed_ms],
        )?;
        Ok(())
    }

    /// The most recent run, open or closed.
    pub fn assignment_latest(&self) -> Result<Option<AssignmentRunRow>> {
        let conn = self.conn.lock().expect("storage lock poisoned");
        let mut statement = conn.prepare(
            "SELECT id, title, language, duration_secs, started_ms, closed_ms\n             FROM assignment_runs ORDER BY id DESC LIMIT 1",
        )?;
        let mut rows = statement.query([])?;
        if let Some(row) = rows.next()? {
            return Ok(Some(AssignmentRunRow {
                id: row.get(0)?,
                title: row.get(1)?,
                language: row.get(2)?,
                duration_secs: row.get::<_, i64>(3)?.max(0) as u32,
                started_ms: row.get(4)?,
                closed_ms: row.get(5)?,
            }));
        }
        Ok(None)
    }

    /// Record a hand-in and return its place.
    ///
    /// Places are counted from the hand-in times, so two students inside the
    /// same second share a place and the next one moves to the following number:
    /// sorting by arrival on the console would hide that tie.
    pub fn assignment_submit(
        &self,
        run_id: i64,
        device_id: &str,
        submitted_ms: i64,
    ) -> std::result::Result<u32, String> {
        let conn = self.conn.lock().expect("storage lock poisoned");
        let run = conn
            .query_row(
                "SELECT started_ms, duration_secs, closed_ms FROM assignment_runs WHERE id = ?1",
                params![run_id],
                |row| {
                    Ok((
                        row.get::<_, i64>(0)?,
                        row.get::<_, i64>(1)?,
                        row.get::<_, Option<i64>>(2)?,
                    ))
                },
            )
            .map_err(|_| "این تکلیف پیدا نشد".to_string())?;
        let (started_ms, duration_secs, closed_ms) = run;
        if closed_ms.is_some() {
            return Err("این تکلیف بسته شده است".into());
        }
        let deadline = started_ms + i64::from(duration_secs) * 1000;
        if submitted_ms < started_ms {
            return Err("زمان تحویل پیش از شروع تکلیف است".into());
        }
        if submitted_ms > deadline {
            return Err("زمان تایمر تکلیف تمام شده است".into());
        }
        let inserted = conn
            .execute(
                "INSERT OR IGNORE INTO assignment_submissions (run_id, device_id, submitted_ms)\n                 VALUES (?1, ?2, ?3)",
                params![run_id, device_id, submitted_ms],
            )
            .map_err(|err| err.to_string())?;
        if inserted == 0 {
            return Err("این دستگاه قبلاً تکلیف را تحویل داده است".into());
        }
        // The place comes from the whole ranking, so a hand-in inside the same
        // second gets the shared place the list shows instead of the next number.
        let ranking = Self::ranking_of(&conn, run_id).map_err(|err| err.to_string())?;
        Ok(ranking
            .iter()
            .find(|row| row.device_id == device_id)
            .map(|row| row.rank)
            .unwrap_or(1))
    }

    fn ranking_of(conn: &Connection, run_id: i64) -> Result<Vec<AssignmentSubmissionRow>> {
        let mut statement = conn.prepare(
            "SELECT device_id, submitted_ms FROM assignment_submissions\n             WHERE run_id = ?1 ORDER BY submitted_ms ASC, device_id ASC",
        )?;
        let mut rows = statement.query(params![run_id])?;
        let mut out: Vec<AssignmentSubmissionRow> = Vec::new();
        while let Some(row) = rows.next()? {
            let submitted_ms: i64 = row.get(1)?;
            let rank = match out.last() {
                // A tie inside one second shares the place.
                Some(previous) if (submitted_ms - previous.submitted_ms).abs() < 1000 => {
                    previous.rank
                }
                Some(previous) => previous.rank + 1,
                None => 1,
            };
            out.push(AssignmentSubmissionRow {
                device_id: row.get(0)?,
                submitted_ms,
                rank,
            });
        }
        Ok(out)
    }

    pub fn assignment_ranking(&self, run_id: i64) -> Result<Vec<AssignmentSubmissionRow>> {
        let conn = self.conn.lock().expect("storage lock poisoned");
        Self::ranking_of(&conn, run_id)
    }

    pub fn lesson_start(&self, title: &str, note: &str, started_ms: i64) -> Result<i64> {
        let conn = self.conn.lock().expect("storage lock poisoned");
        conn.execute(
            "INSERT INTO lessons (title, note, started_ms) VALUES (?1, ?2, ?3)",
            params![title, note, started_ms],
        )?;
        Ok(conn.last_insert_rowid())
    }

    /// Close a lesson once; a second close never moves the end time.
    pub fn lesson_close(&self, lesson_id: i64, ended_ms: i64) -> Result<()> {
        let conn = self.conn.lock().expect("storage lock poisoned");
        conn.execute(
            "UPDATE lessons SET ended_ms = ?2 WHERE id = ?1 AND ended_ms IS NULL",
            params![lesson_id, ended_ms],
        )?;
        Ok(())
    }

    /// The open lesson, if there is one.
    pub fn lesson_active(&self) -> Result<Option<LessonRow>> {
        self.lesson_where("ended_ms IS NULL")
    }

    /// The newest lesson, open or closed.
    pub fn lesson_latest(&self) -> Result<Option<LessonRow>> {
        self.lesson_where("1 = 1")
    }

    fn lesson_where(&self, condition: &str) -> Result<Option<LessonRow>> {
        let conn = self.conn.lock().expect("storage lock poisoned");
        let sql = format!(
            "SELECT id, title, note, started_ms, ended_ms FROM lessons
             WHERE {condition} ORDER BY id DESC LIMIT 1"
        );
        let mut statement = conn.prepare(&sql)?;
        let mut rows = statement.query([])?;
        match rows.next()? {
            Some(row) => Ok(Some(LessonRow {
                id: row.get(0)?,
                title: row.get(1)?,
                note: row.get(2)?,
                started_ms: row.get(3)?,
                ended_ms: row.get(4)?,
            })),
            None => Ok(None),
        }
    }

    pub fn lesson_event(
        &self,
        lesson_id: i64,
        kind: &str,
        device_id: Option<&str>,
        ts_ms: i64,
        detail: &str,
    ) -> Result<()> {
        let conn = self.conn.lock().expect("storage lock poisoned");
        conn.execute(
            "INSERT INTO lesson_events (lesson_id, kind, device_id, ts_ms, detail)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![lesson_id, kind, device_id, ts_ms, detail],
        )?;
        Ok(())
    }

    pub fn lesson_events(&self, lesson_id: i64) -> Result<Vec<LessonEventRow>> {
        let conn = self.conn.lock().expect("storage lock poisoned");
        let mut statement = conn.prepare(
            "SELECT id, kind, device_id, ts_ms, detail FROM lesson_events
             WHERE lesson_id = ?1 ORDER BY ts_ms ASC, id ASC",
        )?;
        let mut rows = statement.query(params![lesson_id])?;
        let mut out = Vec::new();
        while let Some(row) = rows.next()? {
            out.push(LessonEventRow {
                id: row.get(0)?,
                kind: row.get(1)?,
                device_id: row.get(2)?,
                ts_ms: row.get(3)?,
                detail: row.get(4)?,
            });
        }
        Ok(out)
    }

    pub fn record_interaction_response(
        &self,
        interaction_id: i64,
        device_id: &str,
        choice: Option<u8>,
        text: &str,
        latency_ms: u32,
        ts: i64,
    ) -> Result<()> {
        let conn = self.conn.lock().expect("storage lock poisoned");
        conn.execute(
            "INSERT INTO interaction_responses (interaction_id, device_id, choice, text, latency_ms, ts)\n             VALUES (?1, ?2, ?3, ?4, ?5, ?6)\n             ON CONFLICT(interaction_id, device_id) DO UPDATE SET\n                 choice = excluded.choice, text = excluded.text,\n                 latency_ms = excluded.latency_ms, ts = excluded.ts",
            params![
                interaction_id,
                device_id,
                choice.map(i64::from),
                text,
                i64::from(latency_ms),
                ts
            ],
        )?;
        Ok(())
    }

    pub fn interaction_responses(&self, interaction_id: i64) -> Result<Vec<InteractionResponseRecord>> {
        let conn = self.conn.lock().expect("storage lock poisoned");
        let mut stmt = conn.prepare(
            "SELECT device_id, choice, text, latency_ms, ts FROM interaction_responses
             WHERE interaction_id = ?1 ORDER BY ts ASC",
        )?;
        let rows = stmt
            .query_map(params![interaction_id], |row| {
                Ok(InteractionResponseRecord {
                    device_id: row.get(0)?,
                    choice: row.get::<_, Option<i64>>(1)?.map(|value| value as u8),
                    text: row.get(2)?,
                    latency_ms: row.get::<_, i64>(3)?.max(0) as u32,
                    ts: row.get(4)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    pub fn schema_version(&self) -> Result<i64> {
        let conn = self.conn.lock().expect("storage lock poisoned");
        let value: Option<String> = conn
            .query_row("SELECT value FROM meta WHERE key = 'schema_version'", [], |row| {
                row.get(0)
            })
            .optional()?;
        Ok(value.and_then(|v| v.parse().ok()).unwrap_or(0))
    }

    /// Insert or refresh a discovered device. Existing authorisation and
    /// classroom assignment are preserved.
    pub fn upsert_discovered(&self, rec: &DiscoveryRecord<'_>) -> Result<()> {
        let conn = self.conn.lock().expect("storage lock poisoned");
        conn.execute(
            r#"
            INSERT INTO devices (
                device_id, display_name, os_name, os_build, arch, profile,
                last_ip, last_seen, agent_version, created_at, updated_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?8, ?8)
            ON CONFLICT(device_id) DO UPDATE SET
                display_name  = excluded.display_name,
                os_name       = excluded.os_name,
                os_build      = excluded.os_build,
                arch          = excluded.arch,
                profile       = excluded.profile,
                last_ip       = excluded.last_ip,
                last_seen     = excluded.last_seen,
                agent_version = excluded.agent_version,
                updated_at    = excluded.updated_at
            "#,
            params![
                rec.device_id,
                rec.display_name,
                rec.os_name,
                rec.os_build,
                rec.arch,
                rec.profile,
                rec.last_ip,
                rec.last_seen,
                rec.agent_version
            ],
        )?;
        Ok(())
    }

    pub fn device(&self, device_id: &str) -> Result<Option<DeviceRecord>> {
        let conn = self.conn.lock().expect("storage lock poisoned");
        conn.query_row(
            "SELECT device_id, display_name, public_key, os_name, os_build, arch, profile,
                    authorized, blocked, classroom_id, student_name, last_ip, last_seen,
                    agent_version, created_at, updated_at
             FROM devices WHERE device_id = ?1",
            params![device_id],
            row_to_device,
        )
        .optional()
        .map_err(Into::into)
    }

    pub fn devices(&self) -> Result<Vec<DeviceRecord>> {
        let conn = self.conn.lock().expect("storage lock poisoned");
        let mut stmt = conn.prepare(
            "SELECT device_id, display_name, public_key, os_name, os_build, arch, profile,
                    authorized, blocked, classroom_id, student_name, last_ip, last_seen,
                    agent_version, created_at, updated_at
             FROM devices ORDER BY display_name COLLATE NOCASE",
        )?;
        let rows = stmt
            .query_map([], row_to_device)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    pub fn set_authorized(&self, device_id: &str, authorized: bool) -> Result<()> {
        let conn = self.conn.lock().expect("storage lock poisoned");
        conn.execute(
            "UPDATE devices SET authorized = ?2, updated_at = ?3 WHERE device_id = ?1",
            params![device_id, authorized as i64, now()],
        )?;
        Ok(())
    }

    pub fn set_blocked(&self, device_id: &str, blocked: bool) -> Result<()> {
        let conn = self.conn.lock().expect("storage lock poisoned");
        conn.execute(
            "UPDATE devices SET blocked = ?2, updated_at = ?3 WHERE device_id = ?1",
            params![device_id, blocked as i64, now()],
        )?;
        Ok(())
    }

    pub fn set_public_key(&self, device_id: &str, key: &[u8]) -> Result<()> {
        let conn = self.conn.lock().expect("storage lock poisoned");
        conn.execute(
            "UPDATE devices SET public_key = ?2, updated_at = ?3 WHERE device_id = ?1",
            params![device_id, key, now()],
        )?;
        Ok(())
    }

    pub fn public_key(&self, device_id: &str) -> Result<Option<Vec<u8>>> {
        let conn = self.conn.lock().expect("storage lock poisoned");
        conn.query_row(
            "SELECT public_key FROM devices WHERE device_id = ?1",
            params![device_id],
            |row| row.get::<_, Option<Vec<u8>>>(0),
        )
        .optional()
        .map(|v| v.flatten())
        .map_err(Into::into)
    }

    pub fn rename_device(&self, device_id: &str, name: &str, student: Option<&str>) -> Result<()> {
        let conn = self.conn.lock().expect("storage lock poisoned");
        conn.execute(
            "UPDATE devices SET display_name = ?2, student_name = COALESCE(?3, student_name),
             updated_at = ?4 WHERE device_id = ?1",
            params![device_id, name, student, now()],
        )?;
        Ok(())
    }

    pub fn assign_classroom(&self, device_id: &str, classroom_id: Option<i64>) -> Result<()> {
        let conn = self.conn.lock().expect("storage lock poisoned");
        conn.execute(
            "UPDATE devices SET classroom_id = ?2, updated_at = ?3 WHERE device_id = ?1",
            params![device_id, classroom_id, now()],
        )?;
        Ok(())
    }

    pub fn create_classroom(&self, name: &str, description: &str) -> Result<i64> {
        let conn = self.conn.lock().expect("storage lock poisoned");
        conn.execute(
            "INSERT INTO classrooms(name, description, created_at) VALUES(?1, ?2, ?3)",
            params![name, description, now()],
        )?;
        Ok(conn.last_insert_rowid())
    }

    pub fn classrooms(&self) -> Result<Vec<ClassroomRecord>> {
        let conn = self.conn.lock().expect("storage lock poisoned");
        let mut stmt =
            conn.prepare("SELECT id, name, description, created_at FROM classrooms ORDER BY name")?;
        let rows = stmt
            .query_map([], |row| {
                Ok(ClassroomRecord {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    description: row.get(2)?,
                    created_at: row.get(3)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    pub fn delete_classroom(&self, id: i64) -> Result<()> {
        let conn = self.conn.lock().expect("storage lock poisoned");
        conn.execute("DELETE FROM classrooms WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn setting(&self, key: &str) -> Result<Option<String>> {
        let conn = self.conn.lock().expect("storage lock poisoned");
        conn.query_row(
            "SELECT value FROM settings WHERE key = ?1",
            params![key],
            |row| row.get(0),
        )
        .optional()
        .map_err(Into::into)
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        let conn = self.conn.lock().expect("storage lock poisoned");
        conn.execute(
            "INSERT INTO settings(key, value) VALUES(?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    pub fn start_session(&self, device_id: &str, actor: &str, started_at: i64) -> Result<i64> {
        let conn = self.conn.lock().expect("storage lock poisoned");
        conn.execute(
            "INSERT INTO sessions(device_id, actor, started_at) VALUES(?1, ?2, ?3)",
            params![device_id, actor, started_at],
        )?;
        Ok(conn.last_insert_rowid())
    }

    pub fn end_session(&self, id: i64, ended_at: i64) -> Result<()> {
        let conn = self.conn.lock().expect("storage lock poisoned");
        conn.execute(
            "UPDATE sessions SET ended_at = ?2 WHERE id = ?1",
            params![id, ended_at],
        )?;
        Ok(())
    }
}

const INTERACTION_SELECT: &str = "\n    SELECT i.id, i.kind, i.prompt, i.options, i.anonymous, i.correct, i.revision,\n           i.sent_ms, i.started_at, i.closed_at,\n           (SELECT COUNT(*) FROM interaction_targets t WHERE t.interaction_id = i.id),\n           (SELECT COUNT(*) FROM interaction_targets t WHERE t.interaction_id = i.id AND t.sent_at IS NOT NULL)\n    FROM interactions i";

fn row_to_interaction(row: &rusqlite::Row<'_>) -> rusqlite::Result<InteractionRecord> {
    let options: String = row.get(3)?;
    Ok(InteractionRecord {
        id: row.get(0)?,
        kind: row.get(1)?,
        prompt: row.get(2)?,
        options: serde_json::from_str(&options).unwrap_or_default(),
        anonymous: row.get::<_, i64>(4)? != 0,
        correct: row.get::<_, Option<i64>>(5)?.map(|value| value as u8),
        revision: row.get::<_, i64>(6)?.max(0) as u64,
        sent_ms: row.get::<_, i64>(7)?.max(0) as u64,
        started_at: row.get(8)?,
        closed_at: row.get(9)?,
        invited: row.get::<_, i64>(10)?.max(0) as usize,
        sent: row.get::<_, i64>(11)?.max(0) as usize,
    })
}

fn row_to_device(row: &rusqlite::Row<'_>) -> rusqlite::Result<DeviceRecord> {
    Ok(DeviceRecord {
        device_id: row.get(0)?,
        display_name: row.get(1)?,
        public_key: row.get(2)?,
        os_name: row.get(3)?,
        os_build: row.get::<_, i64>(4)? as u32,
        arch: row.get(5)?,
        profile: row.get(6)?,
        authorized: row.get::<_, i64>(7)? != 0,
        blocked: row.get::<_, i64>(8)? != 0,
        classroom_id: row.get(9)?,
        student_name: row.get(10)?,
        last_ip: row.get(11)?,
        last_seen: row.get(12)?,
        agent_version: row.get(13)?,
        created_at: row.get(14)?,
        updated_at: row.get(15)?,
    })
}

fn now() -> i64 {
    netsupp_core::jalali::unix_seconds_now()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn discovery<'a>(id: &'a str, name: &'a str) -> DiscoveryRecord<'a> {
        DiscoveryRecord {
            device_id: id,
            display_name: name,
            os_name: "Windows 11",
            os_build: 26100,
            arch: "x86_64",
            profile: "modern",
            last_ip: Some("192.168.1.20"),
            last_seen: now(),
            agent_version: "0.2.0",
        }
    }

    #[test]
    fn stores_and_updates_devices() {
        let store = Store::open_memory().unwrap();
        store
            .upsert_discovered(&discovery("aabbccdd00112233aabbccdd00112233", "LAB-01"))
            .unwrap();
        store
            .upsert_discovered(&discovery("aabbccdd00112233aabbccdd00112233", "LAB-01-renamed"))
            .unwrap();
        let devices = store.devices().unwrap();
        assert_eq!(devices.len(), 1);
        assert_eq!(devices[0].display_name, "LAB-01-renamed");
        assert!(!devices[0].authorized);
    }

    #[test]
    fn discovery_never_authorizes() {
        let store = Store::open_memory().unwrap();
        let id = "00112233445566778899aabbccddeeff";
        store.upsert_discovered(&discovery(id, "LAB-02")).unwrap();
        store.set_authorized(id, true).unwrap();
        store.upsert_discovered(&discovery(id, "LAB-02")).unwrap();
        assert!(store.device(id).unwrap().unwrap().authorized);
    }

    #[test]
    fn pins_public_keys() {
        let store = Store::open_memory().unwrap();
        let id = "11112222333344445555666677778888";
        store.upsert_discovered(&discovery(id, "LAB-03")).unwrap();
        store.set_public_key(id, &[7u8; 32]).unwrap();
        assert_eq!(store.public_key(id).unwrap(), Some(vec![7u8; 32]));
    }

    #[test]
    fn ranks_assignment_hand_ins_by_time_with_ties() {
        let store = Store::open_memory().unwrap();
        let run = store
            .assignment_start("درس اول", "python", 600, 1_000)
            .unwrap();
        assert_eq!(store.assignment_submit(run, "dev-a", 5_000).unwrap(), 1);
        // Inside the same second: a shared place, not second place.
        assert_eq!(store.assignment_submit(run, "dev-b", 5_400).unwrap(), 1);
        assert_eq!(store.assignment_submit(run, "dev-c", 9_000).unwrap(), 2);
        let ranking = store.assignment_ranking(run).unwrap();
        assert_eq!(
            ranking
                .iter()
                .map(|row| (row.device_id.as_str(), row.rank))
                .collect::<Vec<_>>(),
            vec![("dev-a", 1), ("dev-b", 1), ("dev-c", 2)]
        );
    }

    #[test]
    fn refuses_a_hand_in_outside_the_window_or_twice() {
        let store = Store::open_memory().unwrap();
        let run = store
            .assignment_start("درس دوم", "gcc", 60, 1_000_000)
            .unwrap();
        assert!(store.assignment_submit(run, "dev-a", 999_000).is_err());
        assert!(store.assignment_submit(run, "dev-a", 1_061_000).is_err());
        assert!(store.assignment_submit(run, "dev-a", 1_010_000).is_ok());
        assert!(store.assignment_submit(run, "dev-a", 1_020_000).is_err());
        store.assignment_close(run, 1_030_000).unwrap();
        assert!(store.assignment_submit(run, "dev-b", 1_025_000).is_err());
        let latest = store.assignment_latest().unwrap().unwrap();
        assert_eq!(latest.closed_ms, Some(1_030_000));
    }

    #[test]
    fn a_lesson_records_its_timeline_in_order() {
        let store = Store::open_memory().unwrap();
        let id = store.lesson_start("درس اول", "شبکه", 1_000).unwrap();
        assert_eq!(store.lesson_active().unwrap().unwrap().id, id);
        store
            .lesson_event(id, "device_joined", Some("dev-a"), 1_100, "LAB-01")
            .unwrap();
        store
            .lesson_event(id, "assignment", None, 1_050, "تمرین")
            .unwrap();
        let events = store.lesson_events(id).unwrap();
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].kind, "assignment", "timeline is time-ordered");
        assert_eq!(events[1].device_id.as_deref(), Some("dev-a"));

        store.lesson_close(id, 2_000).unwrap();
        assert!(store.lesson_active().unwrap().is_none());
        let latest = store.lesson_latest().unwrap().unwrap();
        assert_eq!(latest.title, "درس اول");
        assert_eq!(latest.ended_ms, Some(2_000));
        // Closing twice never overwrites the first end time.
        store.lesson_close(id, 9_000).unwrap();
        assert_eq!(store.lesson_latest().unwrap().unwrap().ended_ms, Some(2_000));
    }

    #[test]
    fn events_belong_to_their_own_lesson() {
        let store = Store::open_memory().unwrap();
        let first = store.lesson_start("اول", "", 1).unwrap();
        let second = store.lesson_start("دوم", "", 2).unwrap();
        store.lesson_event(first, "start", None, 3, "").unwrap();
        store.lesson_event(second, "start", None, 4, "").unwrap();
        assert_eq!(store.lesson_events(first).unwrap().len(), 1);
        assert_eq!(store.lesson_events(second).unwrap().len(), 1);
    }

    #[test]
    fn manages_classrooms_and_assignment() {
        let store = Store::open_memory().unwrap();
        let id = "22223333444455556666777788889999";
        store.upsert_discovered(&discovery(id, "LAB-04")).unwrap();
        let room = store.create_classroom("Network lab", "Second floor").unwrap();
        store.assign_classroom(id, Some(room)).unwrap();
        assert_eq!(store.classrooms().unwrap().len(), 1);
        assert_eq!(
            store.device(id).unwrap().unwrap().classroom_id,
            Some(room)
        );
        store.delete_classroom(room).unwrap();
        assert_eq!(store.device(id).unwrap().unwrap().classroom_id, None);
    }

    #[test]
    fn settings_roundtrip() {
        let store = Store::open_memory().unwrap();
        assert!(store.setting("enrollment_code").unwrap().is_none());
        store.set_setting("enrollment_code", "ABC123").unwrap();
        store.set_setting("enrollment_code", "XYZ789").unwrap();
        assert_eq!(
            store.setting("enrollment_code").unwrap().as_deref(),
            Some("XYZ789")
        );
    }

    #[test]
    fn transfer_journal_records_state_changes() {
        let store = Store::open_memory().unwrap();
        store
            .begin_transfer("42", "aabb", "agent", "lesson.mp4", 1024)
            .unwrap();
        store
            .finish_transfer("42", "completed", Some("deadbeef"))
            .unwrap();
        let rows = store.transfers_for("aabb", 10).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].state, "completed");
        assert_eq!(rows[0].size_bytes, 1024);
        assert_eq!(rows[0].sha256.as_deref(), Some("deadbeef"));
    }

    #[test]
    fn queued_deliveries_are_listed_oldest_first_and_leave_the_queue() {
        let store = Store::open_memory().unwrap();
        store.queue_transfer("1", "dev-a", "first.pdf", 10).unwrap();
        store.queue_transfer("2", "dev-a", "second.pdf", 20).unwrap();
        store.queue_transfer("3", "dev-b", "other.pdf", 30).unwrap();
        let pending = store.pending_transfers("dev-a").unwrap();
        assert_eq!(pending.len(), 2);
        assert_eq!(pending[0].name, "first.pdf");
        assert_eq!(pending[1].name, "second.pdf");
        store.finish_transfer("1", "completed", None).unwrap();
        let pending = store.pending_transfers("dev-a").unwrap();
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].id, "2");
    }

    #[test]
    fn migrates_a_version_1_database_in_place() {
        let dir = std::env::temp_dir().join(format!(
            "netsupp-store-v1-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("console.db");
        {
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch(
                r#"
                CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
                CREATE TABLE classrooms (id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT NOT NULL UNIQUE,
                    description TEXT NOT NULL DEFAULT '', created_at INTEGER NOT NULL);
                CREATE TABLE devices (device_id TEXT PRIMARY KEY, display_name TEXT NOT NULL,
                    public_key BLOB, os_name TEXT NOT NULL DEFAULT '', os_build INTEGER NOT NULL DEFAULT 0,
                    arch TEXT NOT NULL DEFAULT '', profile TEXT NOT NULL DEFAULT 'modern',
                    authorized INTEGER NOT NULL DEFAULT 0, blocked INTEGER NOT NULL DEFAULT 0,
                    classroom_id INTEGER, student_name TEXT, last_ip TEXT, last_seen INTEGER,
                    agent_version TEXT, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL);
                CREATE TABLE sessions (id INTEGER PRIMARY KEY AUTOINCREMENT, device_id TEXT NOT NULL,
                    actor TEXT NOT NULL DEFAULT '', started_at INTEGER NOT NULL, ended_at INTEGER);
                CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
                INSERT INTO meta(key, value) VALUES('schema_version', '1');
                INSERT INTO devices(device_id, display_name, created_at, updated_at)
                    VALUES('44445555666677778888999900001111', 'LAB-06', 1, 1);
                "#,
            )
            .unwrap();
        }
        {
            let store = Store::open(&path).unwrap();
            assert_eq!(store.schema_version().unwrap(), SCHEMA_VERSION);
            assert_eq!(store.devices().unwrap().len(), 1, "existing rows are preserved");
            let conn = store.conn.lock().unwrap();
            assert!(has_column(&conn, "sessions", "mode").unwrap());
            let transfers: i64 = conn
                .query_row("SELECT COUNT(*) FROM transfers", [], |row| row.get(0))
                .unwrap();
            assert_eq!(transfers, 0);
        }
        // Opening again is a no-op, not a second migration.
        {
            let store = Store::open(&path).unwrap();
            assert_eq!(store.schema_version().unwrap(), SCHEMA_VERSION);
        }
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn interactions_journal_targets_and_responses() {
        let store = Store::open_memory().unwrap();
        let targets = vec!["dev-a".to_string(), "dev-b".to_string()];
        let id = store
            .start_interaction(
                "poll",
                "Which protocol?",
                &["TCP".into(), "UDP".into()],
                true,
                Some(1),
                4,
                1_000,
                &targets,
            )
            .unwrap();
        let open = store.open_interaction().unwrap().unwrap();
        assert_eq!(open.id, id);
        assert_eq!(open.options, vec!["TCP", "UDP"]);
        assert_eq!(open.correct, Some(1));
        assert_eq!(open.invited, 2);
        assert_eq!(open.sent, 0);
        assert!(open.anonymous);

        // An offline device keeps the interaction queued until it answers.
        assert_eq!(store.open_interactions_for("dev-b").unwrap().len(), 1);
        store.mark_interaction_sent(id, "dev-a").unwrap();
        store
            .record_interaction_response(id, "dev-a", Some(1), "", 120, 10)
            .unwrap();
        assert!(store.open_interactions_for("dev-a").unwrap().is_empty());
        assert_eq!(store.open_interactions_for("dev-b").unwrap().len(), 1);

        let responses = store.interaction_responses(id).unwrap();
        assert_eq!(responses.len(), 1);
        assert_eq!(responses[0].choice, Some(1));
        assert_eq!(responses[0].latency_ms, 120);

        // Starting a second interaction closes the first.
        let second = store
            .start_interaction("hand", "", &[], false, None, 5, 2_000, &targets)
            .unwrap();
        assert!(second > id);
        assert!(store.interaction(id).unwrap().unwrap().closed_at.is_some());
        assert_eq!(store.close_interaction().unwrap(), Some(second));
        assert!(store.open_interaction().unwrap().is_none());
    }

    #[test]
    fn migrates_a_version_2_database_to_interactions() {
        let dir = std::env::temp_dir().join(format!(
            "netsupp-store-v2-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("console.db");
        {
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch(
                r#"
                CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
                CREATE TABLE classrooms (id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT NOT NULL UNIQUE,
                    description TEXT NOT NULL DEFAULT '', created_at INTEGER NOT NULL);
                CREATE TABLE devices (device_id TEXT PRIMARY KEY, display_name TEXT NOT NULL,
                    public_key BLOB, os_name TEXT NOT NULL DEFAULT '', os_build INTEGER NOT NULL DEFAULT 0,
                    arch TEXT NOT NULL DEFAULT '', profile TEXT NOT NULL DEFAULT 'modern',
                    authorized INTEGER NOT NULL DEFAULT 0, blocked INTEGER NOT NULL DEFAULT 0,
                    classroom_id INTEGER, student_name TEXT, last_ip TEXT, last_seen INTEGER,
                    agent_version TEXT, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL);
                CREATE TABLE sessions (id INTEGER PRIMARY KEY AUTOINCREMENT, device_id TEXT NOT NULL,
                    actor TEXT NOT NULL DEFAULT '', started_at INTEGER NOT NULL, ended_at INTEGER,
                    mode TEXT NOT NULL DEFAULT 'view');
                CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
                CREATE TABLE transfers (id TEXT PRIMARY KEY, device_id TEXT NOT NULL,
                    direction TEXT NOT NULL, name TEXT NOT NULL, size_bytes INTEGER NOT NULL DEFAULT 0,
                    sha256 TEXT, state TEXT NOT NULL DEFAULT 'pending',
                    created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL);
                CREATE TABLE transfer_chunks (transfer_id TEXT NOT NULL, idx INTEGER NOT NULL,
                    crc32 INTEGER NOT NULL, PRIMARY KEY (transfer_id, idx));
                INSERT INTO meta(key, value) VALUES('schema_version', '2');
                INSERT INTO transfers(id, device_id, direction, name, created_at, updated_at)
                    VALUES('77', 'dev-a', 'agent', 'lesson.pdf', 1, 1);
                "#,
            )
            .unwrap();
        }
        let store = Store::open(&path).unwrap();
        assert_eq!(store.schema_version().unwrap(), SCHEMA_VERSION);
        assert_eq!(store.transfers_for("dev-a", 10).unwrap().len(), 1);
        assert!(store.open_interaction().unwrap().is_none());
        // The assignment and lesson tables arrive with the same steps, empty on
        // an upgrade.
        assert!(store.assignment_latest().unwrap().is_none());
        assert!(store.lesson_latest().unwrap().is_none());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn persistent_database_survives_reopen() {
        let dir = std::env::temp_dir().join(format!(
            "netsupp-store-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("console.db");
        {
            let store = Store::open(&path).unwrap();
            store
                .upsert_discovered(&discovery("33334444555566667777888899990000", "LAB-05"))
                .unwrap();
        }
        {
            let store = Store::open(&path).unwrap();
            assert_eq!(store.devices().unwrap().len(), 1);
            assert_eq!(store.schema_version().unwrap(), SCHEMA_VERSION);
        }
        std::fs::remove_dir_all(&dir).ok();
    }
}
