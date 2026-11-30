//! Receiving files from the teacher console (Phase 5), including resumption
//! after a disconnect.
//!
//! Data is written to a content-addressed partial file
//! `<received>/.parts/<sha16>-<size>.part` with a small JSON checkpoint next to
//! it. On a new offer for the same digest and size the receiver replies
//! `FileResume` and continues from the last checkpoint instead of starting over.
//! The final name is only used at the very end, after SHA-256 verification, so a
//! partial file never appears under its real name.

use std::path::{Path, PathBuf};

use netsupp_core::config::AgentConfig;
use netsupp_core::files::{crc32, extension_of, sanitize_file_name, FILE_CHUNK_SIZE};
use netsupp_protocol::{FileChunk, FileOffer};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::fs::{File, OpenOptions};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const CHECKPOINT_EVERY: u32 = 8;

#[derive(Debug, Serialize, Deserialize)]
struct PartMeta {
    name: String,
    size: u64,
    sha256: String,
    received: u64,
}

pub struct Opened {
    pub receiver: FileReceiver,
    /// Bytes already verified and on disk before this offer.
    pub resume_from: u64,
}

pub struct FileReceiver {
    pub id: u64,
    pub name: String,
    size: u64,
    received: u64,
    next_index: u32,
    part: PathBuf,
    meta: PathBuf,
    final_path: PathBuf,
    file: File,
    hasher: Sha256,
    sha_hex: String,
    delay_ms: u64,
}

impl FileReceiver {
    /// Validate an offer, then resume a matching partial file or start fresh.
    pub async fn open(
        download_dir: &Path,
        config: &AgentConfig,
        offer: &FileOffer,
    ) -> Result<Opened, String> {
        if offer.size == 0 {
            return Err("The file is empty".into());
        }
        let max_bytes = config.max_file_mb.max(1).saturating_mul(1024 * 1024);
        if offer.size > max_bytes {
            return Err(format!(
                "The file ({} bytes) is larger than this device's limit ({} bytes)",
                netsupp_core::persian::format_bytes_fa(offer.size),
                netsupp_core::persian::format_bytes_fa(max_bytes)
            ));
        }
        if offer.sha256.len() != 32 {
            return Err("The file SHA-256 is not valid".into());
        }
        let name = sanitize_file_name(&offer.name)?;
        if let Some(extension) = extension_of(&name) {
            if config
                .blocked_file_extensions
                .iter()
                .any(|blocked| blocked.eq_ignore_ascii_case(&extension))
            {
                return Err(format!("Receiving a .{extension} file is not allowed"));
            }
        }

        let parts_dir = download_dir.join(".parts");
        tokio::fs::create_dir_all(&parts_dir)
            .await
            .map_err(|err| format!("Could not create the receive folder: {err}"))?;
        let sha_hex = hex(&offer.sha256);
        let key = format!("{}-{}", &sha_hex[..16], offer.size);
        let part = parts_dir.join(format!("{key}.part"));
        let meta_path = parts_dir.join(format!("{key}.json"));

        if let Some(opened) = try_resume(
            download_dir,
            &part,
            &meta_path,
            &name,
            offer,
            &sha_hex,
            config.file_test_chunk_delay_ms,
        )
        .await
        {
            return Ok(opened);
        }

        // Fresh transfer: discard any unusable leftovers for this key.
        let _ = tokio::fs::remove_file(&part).await;
        let _ = tokio::fs::remove_file(&meta_path).await;
        let final_path = unique_path(download_dir, &name);
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&part)
            .await
            .map_err(|err| format!("Could not create the temporary file: {err}"))?;
        let receiver = FileReceiver {
            id: offer.id,
            name,
            size: offer.size,
            received: 0,
            next_index: 0,
            part,
            meta: meta_path,
            final_path,
            file,
            hasher: Sha256::new(),
            sha_hex,
            delay_ms: config.file_test_chunk_delay_ms,
        };
        receiver.checkpoint().await?;
        Ok(Opened {
            receiver,
            resume_from: 0,
        })
    }

    pub async fn write_chunk(&mut self, chunk: &FileChunk) -> Result<(), String> {
        if chunk.id != self.id {
            return Err("The transfer id does not match".into());
        }
        if chunk.data.len() > FILE_CHUNK_SIZE {
            return Err("That file chunk is too large".into());
        }
        if chunk.index != self.next_index {
            return Err(format!(
                "Chunks arrived out of order (expected {}, got {})",
                self.next_index, chunk.index
            ));
        }
        let expected_offset = u64::from(chunk.index) * FILE_CHUNK_SIZE as u64;
        if self.received != expected_offset {
            return Err("Data substitution detected in the transfer".into());
        }
        if crc32(&chunk.data) != chunk.crc32 {
            return Err("The chunk CRC does not match".into());
        }
        if self.received + chunk.data.len() as u64 > self.size {
            return Err("More data arrived than announced".into());
        }
        self.file
            .write_all(&chunk.data)
            .await
            .map_err(|err| format!("Could not write the file: {err}"))?;
        self.hasher.update(&chunk.data);
        self.received += chunk.data.len() as u64;
        self.next_index += 1;
        if self.delay_ms > 0 {
            tokio::time::sleep(std::time::Duration::from_millis(self.delay_ms)).await;
        }
        if self.next_index % CHECKPOINT_EVERY == 0 {
            self.checkpoint().await?;
        }
        Ok(())
    }

    /// Write the checkpoint atomically (temp + rename) so a crash never leaves a
    /// half-written JSON file that would abort the resume.
    async fn checkpoint(&self) -> Result<(), String> {
        let meta = PartMeta {
            name: self.name.clone(),
            size: self.size,
            sha256: self.sha_hex.clone(),
            received: self.received,
        };
        let text = serde_json::to_vec(&meta).map_err(|err| err.to_string())?;
        let tmp = self.meta.with_extension("json.tmp");
        tokio::fs::write(&tmp, &text)
            .await
            .map_err(|err| format!("Could not write the transfer state: {err}"))?;
        tokio::fs::rename(&tmp, &self.meta)
            .await
            .map_err(|err| format!("Could not record the transfer state: {err}"))?;
        Ok(())
    }

    /// Verify the digest, flush to disk and rename the partial file into place.
    pub async fn finish(mut self, expected: &[u8]) -> Result<PathBuf, String> {
        if self.received != self.size {
            let error = format!("Transfer incomplete ({} of {})", self.received, self.size);
            self.discard_files().await;
            return Err(error);
        }
        let digest = self.hasher.clone().finalize();
        if expected.len() != 32 || digest.as_slice() != expected {
            self.discard_files().await;
            return Err("The file SHA-256 does not match".into());
        }
        self.file
            .flush()
            .await
            .map_err(|err| format!("Could not finish writing: {err}"))?;
        self.file
            .sync_all()
            .await
            .map_err(|err| format!("Could not sync the disk: {err}"))?;
        drop(self.file);
        tokio::fs::rename(&self.part, &self.final_path)
            .await
            .map_err(|err| format!("Could not finalise the file: {err}"))?;
        let _ = tokio::fs::remove_file(&self.meta).await;
        Ok(self.final_path)
    }

    /// Abort and delete every trace of this transfer.
    pub async fn abort(self) {
        self.discard_files().await;
    }

    /// Session ended mid-transfer: keep the partial file and checkpoint so the
    /// next offer can resume instead of deleting a possibly large prefix.
    pub async fn detach(mut self) {
        let _ = self.file.flush().await;
        let _ = self.checkpoint().await;
        drop(self.file);
    }

    async fn discard_files(self) {
        drop(self.file);
        let _ = tokio::fs::remove_file(&self.part).await;
        let _ = tokio::fs::remove_file(&self.meta).await;
        let _ = tokio::fs::remove_file(self.meta.with_extension("json.tmp")).await;
    }
}

/// Try to continue an existing partial file. Returns `None` when there is no
/// usable prefix (wrong digest, truncated below the checkpoint, zero bytes).
async fn try_resume(
    download_dir: &Path,
    part: &Path,
    meta_path: &Path,
    name: &str,
    offer: &FileOffer,
    sha_hex: &str,
    delay_ms: u64,
) -> Option<Opened> {
    let bytes = tokio::fs::read(meta_path).await.ok()?;
    let meta: PartMeta = serde_json::from_slice(&bytes).ok()?;
    if meta.size != offer.size || meta.sha256 != sha_hex {
        return None;
    }
    if meta.received == 0
        || meta.received > offer.size
        || meta.received % FILE_CHUNK_SIZE as u64 != 0
    {
        return None;
    }
    let length = tokio::fs::metadata(part).await.ok()?.len();
    if length < meta.received {
        return None;
    }

    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .open(part)
        .await
        .ok()?;
    if length > meta.received {
        // Bytes after the last checkpoint were never hashed; drop them.
        file.set_len(meta.received).await.ok()?;
    }
    let mut reader = File::open(part).await.ok()?;
    let mut hasher = Sha256::new();
    let mut remaining = meta.received;
    let mut buffer = vec![0u8; FILE_CHUNK_SIZE];
    while remaining > 0 {
        let want = remaining.min(FILE_CHUNK_SIZE as u64) as usize;
        let read = reader.read(&mut buffer[..want]).await.ok()?;
        if read == 0 {
            return None;
        }
        hasher.update(&buffer[..read]);
        remaining -= read as u64;
    }
    drop(reader);
    let file = OpenOptions::new().append(true).open(part).await.ok()?;
    Some(Opened {
        receiver: FileReceiver {
            id: offer.id,
            name: name.to_string(),
            size: offer.size,
            received: meta.received,
            next_index: (meta.received / FILE_CHUNK_SIZE as u64) as u32,
            part: part.to_path_buf(),
            meta: meta_path.to_path_buf(),
            final_path: unique_path(download_dir, name),
            file,
            hasher,
            sha_hex: sha_hex.to_string(),
            delay_ms,
        },
        resume_from: meta.received,
    })
}

/// Never overwrite an earlier delivery: append ` (2)`, ` (3)`, … before the
/// extension.
fn unique_path(dir: &Path, name: &str) -> PathBuf {
    let candidate = dir.join(name);
    if !candidate.exists() {
        return candidate;
    }
    let path = Path::new(name);
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("file");
    let extension = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| format!(".{e}"))
        .unwrap_or_default();
    for counter in 2..1000 {
        let candidate = dir.join(format!("{stem} ({counter}){extension}"));
        if !candidate.exists() {
            return candidate;
        }
    }
    dir.join(format!("{stem}-{}{extension}", std::process::id()))
}

/// Remove partial files that were never resumed. A machine that keeps the
/// partial for a day is not coming back for it.
pub async fn prune_stale(download_dir: &Path, max_age: std::time::Duration) {
    let parts_dir = download_dir.join(".parts");
    let Ok(mut entries) = tokio::fs::read_dir(&parts_dir).await else {
        return;
    };
    let now = std::time::SystemTime::now();
    while let Ok(Some(entry)) = entries.next_entry().await {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("part") {
            continue;
        }
        let Ok(metadata) = entry.metadata().await else {
            continue;
        };
        let Ok(modified) = metadata.modified() else {
            continue;
        };
        let Ok(age) = now.duration_since(modified) else {
            continue;
        };
        if age > max_age {
            let _ = tokio::fs::remove_file(&path).await;
            let _ = tokio::fs::remove_file(path.with_extension("json")).await;
        }
    }
}

fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use netsupp_core::config::AgentConfig;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "netsupp-files-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn digest(bytes: &[u8]) -> Vec<u8> {
        Sha256::digest(bytes).to_vec()
    }

    fn offer(name: &str, bytes: &[u8]) -> FileOffer {
        FileOffer {
            id: 7,
            name: name.into(),
            size: bytes.len() as u64,
            sha256: digest(bytes),
        }
    }

    async fn chunk(index: u32, data: &[u8]) -> FileChunk {
        FileChunk {
            id: 7,
            index,
            crc32: crc32(data),
            data: data.to_vec(),
        }
    }

    #[tokio::test]
    async fn receives_and_verifies_a_two_chunk_file() {
        let dir = temp_dir("ok");
        let bytes = vec![0xABu8; FILE_CHUNK_SIZE + 1234];
        let mut receiver = FileReceiver::open(&dir, &AgentConfig::default(), &offer("lesson.mp4", &bytes))
            .await
            .unwrap()
            .receiver;
        let first = &bytes[..FILE_CHUNK_SIZE];
        receiver.write_chunk(&chunk(0, first).await).await.unwrap();
        let second = &bytes[FILE_CHUNK_SIZE..];
        receiver.write_chunk(&chunk(1, second).await).await.unwrap();
        let path = receiver.finish(&digest(&bytes)).await.unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        std::fs::remove_dir_all(dir).ok();
    }

    #[tokio::test]
    async fn resumes_from_the_last_checkpoint() {
        let dir = temp_dir("resume");
        let bytes: Vec<u8> = (0..(FILE_CHUNK_SIZE * 2 + 99))
            .map(|i| (i % 251) as u8)
            .collect();
        let offer = offer("film.mp4", &bytes);

        // Receive one chunk, then detach as if the session dropped.
        let mut first = FileReceiver::open(&dir, &AgentConfig::default(), &offer)
            .await
            .unwrap()
            .receiver;
        first
            .write_chunk(&chunk(0, &bytes[..FILE_CHUNK_SIZE]).await)
            .await
            .unwrap();
        first.detach().await;

        let opened = FileReceiver::open(&dir, &AgentConfig::default(), &offer)
            .await
            .unwrap();
        assert_eq!(opened.resume_from, FILE_CHUNK_SIZE as u64);
        let mut receiver = opened.receiver;
        receiver
            .write_chunk(&chunk(1, &bytes[FILE_CHUNK_SIZE..FILE_CHUNK_SIZE * 2]).await)
            .await
            .unwrap();
        receiver
            .write_chunk(&chunk(2, &bytes[FILE_CHUNK_SIZE * 2..]).await)
            .await
            .unwrap();
        let path = receiver.finish(&digest(&bytes)).await.unwrap();
        assert_eq!(std::fs::read(path).unwrap(), bytes);
        std::fs::remove_dir_all(dir).ok();
    }

    #[tokio::test]
    async fn a_different_digest_never_resumes_the_partial() {
        let dir = temp_dir("different");
        let old = vec![1u8; FILE_CHUNK_SIZE];
        let mut receiver = FileReceiver::open(&dir, &AgentConfig::default(), &offer("x.bin", &old))
            .await
            .unwrap()
            .receiver;
        receiver
            .write_chunk(&chunk(0, &old).await)
            .await
            .unwrap();
        receiver.detach().await;

        let new = vec![2u8; FILE_CHUNK_SIZE * 2];
        let opened = FileReceiver::open(&dir, &AgentConfig::default(), &offer("x.bin", &new))
            .await
            .unwrap();
        assert_eq!(opened.resume_from, 0);
        opened.receiver.abort().await;
        std::fs::remove_dir_all(dir).ok();
    }

    #[tokio::test]
    async fn a_prefix_shorter_than_the_checkpoint_is_discarded() {
        let dir = temp_dir("truncated");
        let bytes = vec![5u8; FILE_CHUNK_SIZE * 2];
        let mut receiver = FileReceiver::open(&dir, &AgentConfig::default(), &offer("t.bin", &bytes))
            .await
            .unwrap()
            .receiver;
        receiver
            .write_chunk(&chunk(0, &bytes[..FILE_CHUNK_SIZE]).await)
            .await
            .unwrap();
        receiver.detach().await;
        // Simulate a torn write that lost more than one checkpoint.
        let part = std::fs::read_dir(dir.join(".parts"))
            .unwrap()
            .flatten()
            .find(|e| e.path().extension().and_then(|x| x.to_str()) == Some("part"))
            .unwrap()
            .path();
        std::fs::write(&part, b"short").unwrap();
        let opened = FileReceiver::open(&dir, &AgentConfig::default(), &offer("t.bin", &bytes))
            .await
            .unwrap();
        assert_eq!(opened.resume_from, 0);
        opened.receiver.abort().await;
        std::fs::remove_dir_all(dir).ok();
    }

    #[tokio::test]
    async fn rejects_a_corrupted_chunk() {
        let dir = temp_dir("crc");
        let bytes = vec![1u8; 10];
        let mut receiver = FileReceiver::open(&dir, &AgentConfig::default(), &offer("a.bin", &bytes))
            .await
            .unwrap()
            .receiver;
        let error = receiver
            .write_chunk(&FileChunk {
                id: 7,
                index: 0,
                crc32: 0,
                data: bytes,
            })
            .await
            .unwrap_err();
        assert!(error.contains("CRC"));
        receiver.abort().await;
        std::fs::remove_dir_all(dir).ok();
    }

    #[tokio::test]
    async fn rejects_blocked_extensions_and_oversized_files() {
        let dir = temp_dir("policy");
        let bytes = vec![1u8; 4];
        assert!(FileReceiver::open(
            &dir,
            &AgentConfig::default(),
            &offer("setup.exe", &bytes)
        )
        .await
        .is_err());

        let mut small = AgentConfig::default();
        small.max_file_mb = 1;
        let big = vec![0u8; 1024 * 1024 + 1];
        assert!(FileReceiver::open(&dir, &small, &offer("big.bin", &big))
            .await
            .is_err());
        std::fs::remove_dir_all(dir).ok();
    }

    #[tokio::test]
    async fn a_second_delivery_does_not_overwrite_the_first() {
        let dir = temp_dir("dupe");
        let bytes = b"one".to_vec();
        std::fs::write(dir.join("x.txt"), b"old").unwrap();
        let opened = FileReceiver::open(&dir, &AgentConfig::default(), &offer("x.txt", &bytes))
            .await
            .unwrap();
        assert!(opened
            .receiver
            .final_path
            .to_string_lossy()
            .contains("x (2).txt"));
        opened.receiver.abort().await;
        std::fs::remove_dir_all(dir).ok();
    }
}
