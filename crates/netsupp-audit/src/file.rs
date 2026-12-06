//! The trail on disk: one JSON entry per line, appended and flushed as each
//! action happens, and read back before `verify` says whether it is intact.
//!
//! The file is the product here, not a cache: a line that is edited, removed
//! or inserted in the middle breaks the chain at the first entry that no
//! longer matches, and `open` refuses to carry on from a broken trail.

use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};

use thiserror::Error;

use crate::{AuditError, AuditTrail, Entry};

#[derive(Debug, Error)]
pub enum AuditFileError {
    #[error("the audit file {path} could not be read: {source}")]
    Read {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("the audit file {path} could not be written: {source}")]
    Write {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("line {line} of the audit file {path} is not an entry: {source}")]
    Line {
        path: PathBuf,
        line: usize,
        #[source]
        source: serde_json::Error,
    },
    #[error("an audit entry could not be encoded: {0}")]
    Encode(serde_json::Error),
    #[error("the audit file {path} is broken at entry {index}")]
    Broken { path: PathBuf, index: usize },
}

/// One trail that lives in one file.
#[derive(Debug)]
pub struct AuditFile {
    path: PathBuf,
    trail: AuditTrail,
}

impl AuditFile {
    /// Read the trail, if the file exists, and check it before returning.
    /// A missing file is an empty chain, not an error.
    pub fn open(path: impl Into<PathBuf>) -> Result<Self, AuditFileError> {
        let path = path.into();
        if !path.exists() {
            return Ok(Self {
                path,
                trail: AuditTrail::new(),
            });
        }
        let file = File::open(&path).map_err(|source| AuditFileError::Read {
            path: path.clone(),
            source,
        })?;
        let reader = BufReader::new(file);
        let mut entries = Vec::new();
        for (index, line) in reader.lines().enumerate() {
            let line = line.map_err(|source| AuditFileError::Read {
                path: path.clone(),
                source,
            })?;
            if line.trim().is_empty() {
                continue;
            }
            let entry: Entry =
                serde_json::from_str(&line).map_err(|source| AuditFileError::Line {
                    path: path.clone(),
                    line: index + 1,
                    source,
                })?;
            entries.push(entry);
        }
        let trail = AuditTrail::from_entries(entries);
        match trail.verify() {
            Ok(_) => Ok(Self { path, trail }),
            Err(AuditError::Broken(index)) => Err(AuditFileError::Broken { path, index }),
        }
    }

    /// Append one action and put its line at the end of the file before
    /// returning, so a crash after the return cannot lose what the program
    /// already logged.
    pub fn append(
        &mut self,
        actor: &str,
        action: &str,
        detail: &str,
    ) -> Result<&Entry, AuditFileError> {
        // Build the next chain on a copy. If the disk write fails, the
        // in-memory trail must not contain an entry that never reached disk.
        let mut next = self.trail.clone();
        let entry = next.append(actor, action, detail).clone();
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent).map_err(|source| AuditFileError::Write {
                path: self.path.clone(),
                source,
            })?;
        }
        let line = serde_json::to_string(&entry).map_err(AuditFileError::Encode)?;
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
            .map_err(|source| AuditFileError::Write {
                path: self.path.clone(),
                source,
            })?;
        let mut line = line;
        line.push('\n');
        file.write_all(line.as_bytes())
            .and_then(|_| file.sync_all())
            .map_err(|source| AuditFileError::Write {
                path: self.path.clone(),
                source,
            })?;
        self.trail = next;
        Ok(self
            .trail
            .entries()
            .last()
            .expect("the entry was just pushed"))
    }

    pub fn entries(&self) -> &[Entry] {
        self.trail.entries()
    }

    pub fn verify(&self) -> Result<usize, AuditError> {
        self.trail.verify()
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("netsupp-audit-file-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("the test folder");
        dir
    }

    #[test]
    fn the_trail_round_trips_through_the_file() {
        let dir = folder("round-trip");
        let path = dir.join("audit.jsonl");
        {
            let mut audit = AuditFile::open(&path).expect("an empty trail");
            audit
                .append("teacher", "started", "the console started")
                .unwrap();
            audit.append("teacher", "enrolled", "device=aa").unwrap();
            audit.append("student", "command", "lock").unwrap();
        }
        let audit = AuditFile::open(&path).expect("the written trail");
        assert_eq!(audit.verify(), Ok(3));
        assert_eq!(audit.entries()[1].action, "enrolled");
        assert_eq!(audit.entries()[2].detail, "lock");
    }

    #[test]
    fn a_changed_line_is_refused_at_its_index() {
        let dir = folder("changed");
        let path = dir.join("audit.jsonl");
        {
            let mut audit = AuditFile::open(&path).expect("an empty trail");
            audit.append("teacher", "started", "one").unwrap();
            audit.append("teacher", "enrolled", "two").unwrap();
        }
        let text = fs::read_to_string(&path).expect("the written file");
        let changed = text.replacen("enrolled", "enrolleD", 1);
        fs::write(&path, changed).expect("the changed file");
        match AuditFile::open(&path) {
            Err(AuditFileError::Broken { index, .. }) => assert_eq!(index, 1),
            other => panic!("a changed line must be refused, got {other:?}"),
        }
    }

    #[test]
    fn a_removed_line_is_refused_at_the_first_entry() {
        let dir = folder("removed");
        let path = dir.join("audit.jsonl");
        {
            let mut audit = AuditFile::open(&path).expect("an empty trail");
            audit.append("teacher", "started", "one").unwrap();
            audit.append("teacher", "enrolled", "two").unwrap();
        }
        let text = fs::read_to_string(&path).expect("the written file");
        let last = text.lines().last().expect("the last line").to_string();
        fs::write(&path, format!("{last}\n")).expect("the shortened file");
        match AuditFile::open(&path) {
            Err(AuditFileError::Broken { index, .. }) => assert_eq!(index, 0),
            other => panic!("a removed line must be refused, got {other:?}"),
        }
    }

    #[test]
    fn a_missing_file_starts_an_empty_chain() {
        let dir = folder("missing");
        let path = dir.join("audit.jsonl");
        let mut audit = AuditFile::open(&path).expect("an empty trail");
        assert_eq!(audit.verify(), Ok(0));
        audit.append("teacher", "started", "one").unwrap();
        assert_eq!(audit.verify(), Ok(1));
        assert!(path.exists(), "the first append must create the file");
    }
}
