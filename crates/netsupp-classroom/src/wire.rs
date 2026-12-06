//! One framed message over a TCP connection, with a bounded wait so a silent
//! peer cannot hold a session open forever.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::Duration;

use anyhow::{Context, bail};
use netsupp_protocol::frame::{HEADER_LEN, MAX_BODY};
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
    let mut header = [0u8; HEADER_LEN];
    stream
        .read_exact(&mut header)
        .context("the header did not arrive")?;
    let length = checked_header(&header)?;
    let mut bytes = Vec::with_capacity(HEADER_LEN + length);
    bytes.extend_from_slice(&header);
    bytes.resize(HEADER_LEN + length, 0);
    stream
        .read_exact(&mut bytes[HEADER_LEN..])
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
    let mut header = [0u8; HEADER_LEN];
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
    let length = checked_header(&header)?;
    let mut bytes = Vec::with_capacity(HEADER_LEN + length);
    bytes.extend_from_slice(&header);
    bytes.resize(HEADER_LEN + length, 0);
    stream
        .read_exact(&mut bytes[HEADER_LEN..])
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

/// Check the fixed header before a single byte of the announced body is
/// allocated. The length is 32 bits, so a peer can otherwise ask for 4 GiB.
fn checked_header(header: &[u8; HEADER_LEN]) -> anyhow::Result<usize> {
    if header[0..4] != *b"NS2\0" {
        bail!("the peer does not speak the NetSupp frame format");
    }
    let version = u16::from_be_bytes([header[4], header[5]]);
    if version != VERSION {
        bail!("the peer speaks version {version}, this build speaks {VERSION}");
    }
    let length = u32::from_be_bytes([header[6], header[7], header[8], header[9]]) as usize;
    if length > MAX_BODY {
        bail!("the peer announced a {length}-byte body, over the {MAX_BODY}-byte limit");
    }
    Ok(length)
}

pub fn write(stream: &mut TcpStream, frame: &Frame) -> anyhow::Result<()> {
    write_bytes(stream, &frame.encode())
}

/// Write a frame that is already encoded. One screen picture is built once
/// and then shared by every student, so the writer does not encode the same
/// body again for each connection.
pub fn write_bytes(stream: &mut TcpStream, bytes: &[u8]) -> anyhow::Result<()> {
    stream
        .write_all(bytes)
        .context("the frame could not be written")?;
    stream
        .flush()
        .context("the connection could not be flushed")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{TcpListener, TcpStream};

    #[test]
    fn a_keyframe_crosses_a_real_socket() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a loopback port");
        let address = listener.local_addr().expect("the address");
        let reader = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("a connection");
            read(&mut stream).expect("one frame")
        });
        let mut client = TcpStream::connect(address).expect("a connection");
        let body = vec![3u8; 300_000];
        let sent = Frame::new(body.clone()).expect("a keyframe body");
        write(&mut client, &sent).expect("written");
        let received = reader.join().expect("the reader thread");
        assert_eq!(received.body, body);
    }

    #[test]
    fn an_oversized_header_is_refused_before_its_body_is_buffered() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a loopback port");
        let address = listener.local_addr().expect("the address");
        let reader = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("a connection");
            read(&mut stream)
        });
        let mut client = TcpStream::connect(address).expect("a connection");
        let mut header = [0u8; HEADER_LEN];
        header[0..4].copy_from_slice(b"NS2\0");
        header[4..6].copy_from_slice(&VERSION.to_be_bytes());
        header[6..10].copy_from_slice(&u32::MAX.to_be_bytes());
        client.write_all(&header).expect("the header");
        assert!(reader.join().expect("the reader thread").is_err());
    }
}
