//! One framed message over a TCP connection, with a bounded wait so a silent
//! peer cannot hold a session open forever.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::Duration;

use anyhow::{Context, bail};
use netsupp_protocol::{Frame, ProtocolError, VERSION};

/// How long the handshake may take before the connection is given up.
pub const READ_TIMEOUT: Duration = Duration::from_secs(30);

pub fn read(stream: &mut TcpStream) -> anyhow::Result<Frame> {
    read_with(stream, READ_TIMEOUT)
}

/// Read one frame, waiting at most `wait`. A health loop uses a shorter wait
/// than the handshake, so a dead student is noticed while it is still news.
pub fn read_with(stream: &mut TcpStream, wait: Duration) -> anyhow::Result<Frame> {
    stream
        .set_read_timeout(Some(wait))
        .context("the read timeout could not be set")?;
    let mut header = [0u8; 8];
    stream
        .read_exact(&mut header)
        .context("the header did not arrive")?;
    let length = u16::from_be_bytes([header[6], header[7]]) as usize;
    let mut bytes = Vec::with_capacity(8 + length);
    bytes.extend_from_slice(&header);
    bytes.resize(8 + length, 0);
    stream
        .read_exact(&mut bytes[8..])
        .context("the body did not arrive")?;
    match Frame::decode(&bytes) {
        Ok((frame, _used)) => Ok(frame),
        Err(err) => {
            if let ProtocolError::Version(version) = err {
                bail!("the peer speaks version {version}, this build speaks {VERSION}");
            }
            Err(err.into())
        }
    }
}

/// Read one frame, or `None` when the peer simply had nothing to say inside
/// `wait`. A quiet connection is not a broken one: a student that keeps its
/// session open through a long lesson must not drop it every thirty seconds.
pub fn read_idle(stream: &mut TcpStream, wait: Duration) -> anyhow::Result<Option<Frame>> {
    stream
        .set_read_timeout(Some(wait))
        .context("the read timeout could not be set")?;
    let mut header = [0u8; 8];
    match stream.read_exact(&mut header) {
        Ok(()) => {}
        Err(err)
            if err.kind() == std::io::ErrorKind::WouldBlock
                || err.kind() == std::io::ErrorKind::TimedOut =>
        {
            return Ok(None);
        }
        Err(err) => return Err(err).context("the header did not arrive"),
    }
    let length = u16::from_be_bytes([header[6], header[7]]) as usize;
    let mut bytes = Vec::with_capacity(8 + length);
    bytes.extend_from_slice(&header);
    bytes.resize(8 + length, 0);
    stream
        .read_exact(&mut bytes[8..])
        .context("the body did not arrive")?;
    match Frame::decode(&bytes) {
        Ok((frame, _used)) => Ok(Some(frame)),
        Err(err) => {
            if let ProtocolError::Version(version) = err {
                bail!("the peer speaks version {version}, this build speaks {VERSION}");
            }
            Err(err.into())
        }
    }
}

pub fn write(stream: &mut TcpStream, frame: &Frame) -> anyhow::Result<()> {
    stream
        .write_all(&frame.encode())
        .context("the frame could not be written")?;
    stream
        .flush()
        .context("the connection could not be flushed")?;
    Ok(())
}
