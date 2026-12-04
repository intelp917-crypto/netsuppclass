//! Sending one file to one student.
//!
//! The teacher's console reads the file, states its name, size and SHA-256 in
//! one offer, then sends the bytes in chunks that fit a frame and finishes
//! with `FileDone`. The student answers with one `FileResult`, and only that
//! answer moves the card from "sending" to "delivered".

use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use anyhow::{Context, bail};
use netsupp_protocol::Message;
use netsupp_protocol::message::MAX_CHUNK;

use crate::console::log_line;
use crate::files;
use crate::state::{ClassroomState, Transfer, TransferState};

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

pub fn send(
    device: &str,
    path: &Path,
    sender: &std::sync::mpsc::Sender<Message>,
    state: &Arc<Mutex<ClassroomState>>,
    data_dir: &Path,
) -> anyhow::Result<()> {
    let bytes = std::fs::read(path)
        .with_context(|| format!("the file {} could not be read", path.display()))?;
    if bytes.len() as u64 > files::MAX_FILE {
        bail!("the file is larger than the 64 MB transfer limit");
    }
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .and_then(files::safe_name)
        .context("the file name is not a plain file name")?;
    let total = bytes.len() as u64;
    let sha256 = files::sha256_hex(&bytes);
    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    log_line(
        data_dir,
        &format!("sending file device={device} name={name} bytes={total}"),
    );

    {
        let mut state = state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        state.set_transfer(
            device,
            Transfer {
                name: name.clone(),
                sent: 0,
                total,
                state: TransferState::Sending,
                detail: String::new(),
            },
        );
    }

    let offer = Message::FileOffer {
        id,
        name,
        size: total,
        sha256,
    };
    sender
        .send(offer)
        .map_err(|_| anyhow::anyhow!("the student is no longer connected"))?;

    let mut offset = 0u64;
    for chunk in bytes.chunks(MAX_CHUNK) {
        let message = Message::FileChunk {
            id,
            offset,
            data: chunk.to_vec(),
        };
        sender
            .send(message)
            .map_err(|_| anyhow::anyhow!("the student is no longer connected"))?;
        offset += chunk.len() as u64;
        let mut state = state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        state.transfer_progress(device, offset);
    }
    sender
        .send(Message::FileDone { id })
        .map_err(|_| anyhow::anyhow!("the student is no longer connected"))?;
    Ok(())
}
