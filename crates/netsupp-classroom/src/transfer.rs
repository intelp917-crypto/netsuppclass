//! Sending one file to one student.
//!
//! The teacher's console reads the file, states its name, size and SHA-256 in
//! one offer, then sends the bytes in chunks that fit a frame and finishes
//! with `FileDone`. The student answers with one `FileResult`, and only that
//! answer moves the card from "sending" to "delivered".

use std::io::Read;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use anyhow::{Context, bail};
use netsupp_protocol::Message;
use netsupp_protocol::message::MAX_CHUNK;

use crate::console::{Outbound, OutboundSender, log_line};
use crate::files;
use crate::state::{ClassroomState, Transfer, TransferState};

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

pub fn send(
    device: &str,
    path: &Path,
    sender: &OutboundSender,
    state: &Arc<Mutex<ClassroomState>>,
    data_dir: &Path,
) -> anyhow::Result<()> {
    let total = std::fs::metadata(path)
        .with_context(|| format!("the file {} could not be read", path.display()))?
        .len();
    if total > files::MAX_FILE {
        bail!("the file is larger than the 64 MB transfer limit");
    }
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .and_then(files::safe_name)
        .context("the file name is not a plain file name")?;
    let sha256 = files::sha256_file(path)
        .with_context(|| format!("the file {} could not be read", path.display()))?;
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
        .send(Outbound::Message(offer))
        .map_err(|_| anyhow::anyhow!("the student is no longer connected"))?;

    // The file is read one chunk at a time; a 64 MB lesson never needs a 64 MB
    // allocation just to be sent.
    let mut file = std::fs::File::open(path)
        .with_context(|| format!("the file {} could not be read", path.display()))?;
    let mut buffer = vec![0u8; MAX_CHUNK];
    let mut offset = 0u64;
    loop {
        let read = file
            .read(&mut buffer)
            .with_context(|| format!("the file {} could not be read", path.display()))?;
        if read == 0 {
            break;
        }
        let message = Message::FileChunk {
            id,
            offset,
            data: buffer[..read].to_vec(),
        };
        sender
            .send(Outbound::Message(message))
            .map_err(|_| anyhow::anyhow!("the student is no longer connected"))?;
        offset += read as u64;
        let mut state = state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        state.transfer_progress(device, offset);
    }
    if offset != total {
        bail!("the file changed while it was being sent");
    }
    sender
        .send(Outbound::Message(Message::FileDone { id }))
        .map_err(|_| anyhow::anyhow!("the student is no longer connected"))?;
    Ok(())
}
