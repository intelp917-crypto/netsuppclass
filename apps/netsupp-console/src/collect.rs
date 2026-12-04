//! Receiving assignment bundles from students (Phase 5).
//!
//! The agent packs one folder and streams it after a `FileOffer`; the console
//! accepts that offer implicitly, writes to a `.part` file and renames it only
//! after the whole-bundle SHA-256 matches, so a half-written bundle never
//! appears under its final name.

use std::path::{Path, PathBuf};

use netsupp_core::files::{crc32, extension_of, sanitize_file_name};
use netsupp_protocol::{FileChunk, FileOffer};
use sha2::{Digest, Sha256};
use tokio::fs::{File, OpenOptions};
use tokio::io::AsyncWriteExt;

/// Same ceiling as the agent's packer; a bigger offer is refused outright.
pub const MAX_BUNDLE_BYTES: u64 = 64 * 1024 * 1024;

impl std::fmt::Debug for Receiver {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("collect::Receiver")
            .field("id", &self.id)
            .field("name", &self.name)
            .field("received", &self.received)
            .field("size", &self.size)
            .finish()
    }
}

pub struct Receiver {
    pub id: u64,
    pub name: String,
    size: u64,
    received: u64,
    next_index: u32,
    dir: PathBuf,
    part: PathBuf,
    hasher: Sha256,
    file: File,
}

impl Receiver {
    /// Validate an offer from a student and open its partial file.
    pub async fn open(dir: &Path, offer: &FileOffer) -> Result<Self, String> {
        if offer.size == 0 {
            return Err("بستهٔ تکالیف خالی است".into());
        }
        if offer.size > MAX_BUNDLE_BYTES {
            return Err(format!(
                "بستهٔ تکالیف بزرگ‌تر از سقف ({}) است",
                netsupp_core::persian::format_bytes_fa(MAX_BUNDLE_BYTES)
            ));
        }
        if offer.sha256.len() != 32 {
            return Err("SHA-256 بستهٔ تکالیف معتبر نیست".into());
        }
        let name = sanitize_file_name(&offer.name)?;
        if extension_of(&name).as_deref() != Some("zip") {
            return Err("بستهٔ تکالیف باید یک فایل ZIP باشد".into());
        }
        let parts = dir.join(".parts");
        tokio::fs::create_dir_all(&parts)
            .await
            .map_err(|err| format!("ساخت پوشهٔ دریافت ممکن نشد: {err}"))?;
        let part = parts.join(format!("{}.part", offer.id));
        let file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(&part)
            .await
            .map_err(|err| format!("ساخت فایل موقت دریافت ممکن نشد: {err}"))?;
        Ok(Self {
            id: offer.id,
            name,
            size: offer.size,
            received: 0,
            next_index: 0,
            dir: dir.to_path_buf(),
            part,
            hasher: Sha256::new(),
            file,
        })
    }

    /// Write one 256 KiB chunk after checking its index, bound and CRC.
    pub async fn write_chunk(&mut self, chunk: &FileChunk) -> Result<(), String> {
        if chunk.id != self.id {
            return Err("قطعه به این انتقال تعلق ندارد".into());
        }
        if chunk.index != self.next_index {
            return Err(format!(
                "قطعهٔ {} جای {} است",
                chunk.index, self.next_index
            ));
        }
        let offset = self.received + chunk.data.len() as u64;
        if offset > self.size {
            return Err("قطعه از اندازهٔ بسته بیشتر است".into());
        }
        if crc32(&chunk.data) != chunk.crc32 {
            return Err(format!("CRC قطعهٔ {} نمی‌خواند", chunk.index));
        }
        self.file
            .write_all(&chunk.data)
            .await
            .map_err(|err| format!("نوشتن قطعه ممکن نشد: {err}"))?;
        self.hasher.update(&chunk.data);
        self.received = offset;
        self.next_index += 1;
        Ok(())
    }

    /// Verify the whole-bundle digest and move the bundle to its final name.
    pub async fn finish(mut self, sha256: &[u8]) -> Result<PathBuf, String> {
        let digest = self.hasher.finalize();
        if digest.as_slice() != sha256 {
            let _ = tokio::fs::remove_file(&self.part).await;
            return Err("SHA-256 بستهٔ تکالیف نمی‌خواند".into());
        }
        if self.received != self.size {
            let _ = tokio::fs::remove_file(&self.part).await;
            return Err(format!(
                "بستهٔ تکالیف ناقص است ({} از {} بایت)",
                self.received, self.size
            ));
        }
        self.file
            .flush()
            .await
            .map_err(|err| format!("نوشتن بستهٔ تکالیف ممکن نشد: {err}"))?;
        let final_path = unique_path(&self.dir, &self.name);
        tokio::fs::rename(&self.part, &final_path)
            .await
            .map_err(|err| format!("جابه‌جایی بستهٔ تکالیف ممکن نشد: {err}"))?;
        Ok(final_path)
    }

    /// Drop a transfer that the student aborted or that failed.
    pub async fn abort(self) {
        let _ = tokio::fs::remove_file(&self.part).await;
    }
}

/// A received bundle never overwrites an earlier one: `name (2).zip` instead.
fn unique_path(dir: &Path, name: &str) -> PathBuf {
    let path = dir.join(name);
    if !path.exists() {
        return path;
    }
    let (stem, extension) = match name.rsplit_once('.') {
        Some((stem, extension)) => (stem, format!(".{extension}")),
        None => (name, String::new()),
    };
    for counter in 2..1000 {
        let candidate = dir.join(format!("{stem} ({counter}){extension}"));
        if !candidate.exists() {
            return candidate;
        }
    }
    dir.join(format!("{stem}-{}{extension}", std::process::id()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use netsupp_core::files::FILE_CHUNK_SIZE;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "netsupp-console-collect-{tag}-{}-{}",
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
            id: 4,
            name: name.into(),
            size: bytes.len() as u64,
            sha256: digest(bytes),
        }
    }

    fn chunk(index: u32, data: &[u8]) -> FileChunk {
        FileChunk {
            id: 4,
            index,
            crc32: crc32(data),
            data: data.to_vec(),
        }
    }

    #[tokio::test]
    async fn receives_and_verifies_a_two_chunk_bundle() {
        let dir = temp_dir("ok");
        let bytes = vec![0x5Au8; FILE_CHUNK_SIZE + 321];
        let mut receiver = Receiver::open(&dir, &offer("درس اول.zip", &bytes))
            .await
            .unwrap();
        receiver
            .write_chunk(&chunk(0, &bytes[..FILE_CHUNK_SIZE]))
            .await
            .unwrap();
        receiver
            .write_chunk(&chunk(1, &bytes[FILE_CHUNK_SIZE..]))
            .await
            .unwrap();
        let path = receiver.finish(&digest(&bytes)).await.unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        assert_eq!(path.file_name().unwrap(), "درس اول.zip");
        std::fs::remove_dir_all(dir).ok();
    }

    #[tokio::test]
    async fn refuses_a_wrong_digest_and_a_bad_extension() {
        let dir = temp_dir("bad");
        let bytes = b"bundle".to_vec();
        let mut receiver = Receiver::open(&dir, &offer("a.zip", &bytes)).await.unwrap();
        receiver.write_chunk(&chunk(0, &bytes)).await.unwrap();
        assert!(receiver.finish(&digest(b"other")).await.is_err());
        assert!(Receiver::open(&dir, &offer("a.txt", &bytes)).await.is_err());
        let mut short = offer("a.zip", &bytes);
        short.sha256.truncate(16);
        assert!(Receiver::open(&dir, &short).await.is_err());
        assert!(Receiver::open(&dir, &offer("a.zip", &[])).await.is_err());
        std::fs::remove_dir_all(dir).ok();
    }

    #[tokio::test]
    async fn refuses_a_corrupt_or_out_of_order_chunk() {
        let dir = temp_dir("chunk");
        let bytes = vec![1u8; FILE_CHUNK_SIZE * 2];
        let mut receiver = Receiver::open(&dir, &offer("b.zip", &bytes))
            .await
            .unwrap();
        let mut broken = chunk(1, &bytes[FILE_CHUNK_SIZE..FILE_CHUNK_SIZE * 2]);
        broken.crc32 ^= 1;
        assert!(receiver.write_chunk(&broken).await.is_err());
        assert!(receiver
            .write_chunk(&chunk(1, &bytes[FILE_CHUNK_SIZE..FILE_CHUNK_SIZE * 2]))
            .await
            .is_err());
        receiver.abort().await;
        std::fs::remove_dir_all(dir).ok();
    }
}
