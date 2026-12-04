//! One file arriving from the teacher.
//!
//! The bytes go into a `.part` file in the student's own `received/` folder,
//! never into a path the teacher chose. After the last chunk the size and the
//! SHA-256 from the offer are checked; only then is the part file renamed to
//! the plain name. A refused or interrupted transfer leaves no part behind.

use std::io::Write;
use std::path::{Path, PathBuf};

use netsupp_classroom::files;

use netsupp_protocol::message::MAX_FILE_NAME;

pub struct Incoming {
    id: u64,
    name: String,
    expected: u64,
    sha256: String,
    path: PathBuf,
    part: PathBuf,
    file: std::fs::File,
    written: u64,
    finished: bool,
}

impl Incoming {
    pub fn begin(
        id: u64,
        name: &str,
        size: u64,
        sha256: &str,
        received_dir: &Path,
    ) -> Result<Self, String> {
        let name =
            files::safe_name(name).ok_or_else(|| "the file name is not plain".to_string())?;
        if name.len() > MAX_FILE_NAME {
            return Err("the file name is too long".to_string());
        }
        if size > files::MAX_FILE {
            return Err("the file is larger than the 64 MB limit".to_string());
        }
        if sha256.len() != 64 || !sha256.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err("the SHA-256 in the offer is not a hash".to_string());
        }
        std::fs::create_dir_all(received_dir)
            .map_err(|err| format!("received folder could not be made: {err}"))?;
        let path = received_dir.join(&name);
        let part = received_dir.join(format!(".{id}.part"));
        let file = std::fs::File::create(&part)
            .map_err(|err| format!("the part file could not be made: {err}"))?;
        Ok(Self {
            id,
            name,
            expected: size,
            sha256: sha256.to_string(),
            path,
            part,
            file,
            written: 0,
            finished: false,
        })
    }

    pub fn id(&self) -> u64 {
        self.id
    }

    pub fn write_chunk(&mut self, offset: u64, data: &[u8]) -> Result<(), String> {
        if offset != self.written {
            return Err("a chunk arrived out of order".to_string());
        }
        if self.written + data.len() as u64 > self.expected {
            return Err("a chunk is longer than the offered size".to_string());
        }
        self.file
            .write_all(data)
            .map_err(|err| format!("the chunk could not be written: {err}"))?;
        self.written += data.len() as u64;
        Ok(())
    }

    /// Check the size and the hash, then make the file visible under its
    /// plain name. Returns that name for the answer to the teacher.
    pub fn finish(mut self) -> Result<String, String> {
        self.file
            .flush()
            .map_err(|err| format!("the file could not be flushed: {err}"))?;
        if self.written != self.expected {
            return Err(format!(
                "the file ended at {} of {} bytes",
                self.written, self.expected
            ));
        }
        let actual = files::sha256_file(&self.part)
            .map_err(|err| format!("the part file could not be read: {err}"))?;
        if actual != self.sha256 {
            return Err("the SHA-256 does not match the offer".to_string());
        }
        std::fs::rename(&self.part, &self.path)
            .map_err(|err| format!("the file could not be renamed: {err}"))?;
        self.finished = true;
        Ok(self.name.clone())
    }
}

impl Drop for Incoming {
    fn drop(&mut self) {
        if !self.finished {
            let _ = std::fs::remove_file(&self.part);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use netsupp_classroom::files::{sha256_file, sha256_hex};

    fn temp_dir() -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "netsupp-incoming-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&dir).expect("a temp folder");
        dir
    }

    #[test]
    fn two_chunks_make_the_offered_file() {
        let dir = temp_dir();
        let bytes = b"a lesson";
        let mut incoming =
            Incoming::begin(1, "درس.txt", bytes.len() as u64, &sha256_hex(bytes), &dir)
                .expect("a valid offer");
        incoming
            .write_chunk(0, &bytes[..4])
            .expect("the first chunk");
        incoming
            .write_chunk(4, &bytes[4..])
            .expect("the second chunk");
        let name = incoming.finish().expect("the hash matches");
        assert_eq!(name, "درس.txt");
        assert_eq!(std::fs::read(dir.join("درس.txt")).expect("the file"), bytes);
    }

    #[test]
    fn a_wrong_hash_is_refused_and_no_part_remains() {
        let dir = temp_dir();
        let mut incoming =
            Incoming::begin(2, "lesson.txt", 3, &"0".repeat(64), &dir).expect("a valid offer");
        incoming.write_chunk(0, b"abc").expect("the chunk");
        assert!(incoming.finish().is_err());
        assert!(!dir.join("lesson.txt").exists());
        assert!(!dir.join(".2.part").exists());
    }

    #[test]
    fn a_chunk_out_of_order_is_refused() {
        let dir = temp_dir();
        let mut incoming = Incoming::begin(3, "lesson.txt", 6, &sha256_hex(b"abcdef"), &dir)
            .expect("a valid offer");
        assert!(incoming.write_chunk(3, b"abc").is_err());
    }

    #[test]
    fn a_traversal_name_stays_inside_the_received_folder() {
        let dir = temp_dir();
        let bytes = b"x";
        let mut incoming = Incoming::begin(4, "../evil.exe", 1, &sha256_hex(bytes), &dir)
            .expect("the name is reduced to its last part");
        incoming.write_chunk(0, bytes).expect("the chunk");
        incoming.finish().expect("the hash matches");
        assert!(dir.join("evil.exe").exists());
        assert!(!dir.parent().expect("a parent").join("evil.exe").exists());
    }

    #[test]
    fn the_saved_file_has_the_offered_hash() {
        let dir = temp_dir();
        let bytes = b"lesson";
        let mut incoming = Incoming::begin(
            5,
            "lesson.bin",
            bytes.len() as u64,
            &sha256_hex(bytes),
            &dir,
        )
        .expect("a valid offer");
        incoming.write_chunk(0, bytes).expect("the chunk");
        incoming.finish().expect("the hash matches");
        assert_eq!(
            sha256_file(&dir.join("lesson.bin")).expect("the saved file"),
            sha256_hex(bytes)
        );
    }
}
