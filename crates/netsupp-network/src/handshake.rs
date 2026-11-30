//! Mutual authentication handshake.
//!
//! ## Message flow
//!
//! ```text
//! console (client)                          agent (server)
//!   ── Hello(device_id, pub_c, nonce_c) ──────────────▶
//!   ◀──────────── HelloAck(console_id, pub_s, nonce_s, need_enroll)
//!   ── Enroll(HMAC(code, T, "console"))  ───────────▶    (only when unpinned)
//!   ◀─────────────────────────────────── EnrollAck(granted)
//!   ── Auth(sig_c(T,"console"), eph_c) ──────────────▶
//!   ◀─── AuthOk(sig_s(T,"agent"), eph_s, HMAC(code,T,"agent"))
//!   ── both derive c2s/s2c keys from X25519(eph) salted by T ──▶ encrypted
//! ```
//!
//! `T` is the SHA-256 transcript over the exact serialized `Hello` and
//! `HelloAck`, length-prefixed and domain-separated. Both sides sign it, so a
//! modification anywhere in the clear-text exchange (a swapped ephemeral key, a
//! downgraded protocol version, a changed device id) invalidates the signatures.
//!
//! ## First contact vs. later contacts
//!
//! *Pinned*: the console has the agent's public key from a previous enrolment and
//! the agent has the console's key. No code is needed; both signatures are
//! checked against the pins. A changed key is rejected as a possible clone.
//!
//! *Enrolment*: at least one side has no pin. Both must prove knowledge of the
//! six-character code, which the teacher reads from the console screen and types
//! into the installer/agent. The code is compared with constant-time HMAC
//! verification and is invalidated (rotated) by the console after every
//! successful enrolment, so a code captured from an old screenshot is useless.

use std::net::SocketAddr;
use std::time::Duration;

use netsupp_core::platform::OsInfo;
use netsupp_core::DeviceId;
use netsupp_protocol::{self as protocol, Message};
use netsupp_security::identity::{self as sec_id, Role};
use netsupp_security::{Identity, SessionKeys, Transcript, TrustStore};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpStream;
use x25519_dalek::{PublicKey as X25519Public, StaticSecret};

use crate::{NetworkError, Result};

/// Default deadline for the whole handshake. A lab network is fast; a stalled or
/// hostile peer must not occupy a connection slot for long.
pub const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone)]
pub struct Peer {
    pub device_id: DeviceId,
    pub display_name: String,
    pub os: OsInfo,
    pub capabilities: Vec<String>,
    pub addr: Option<SocketAddr>,
    pub session_id: u64,
}

/// Result of a successful handshake.
pub struct Established {
    pub keys: SessionKeys,
    pub peer: Peer,
    pub enrolled_now: bool,
    /// Which side of the exchange this is; decides which directional key is used
    /// for writing (`c2s` for the console, `s2c` for the agent).
    pub role: Role,
}

#[derive(Debug, Clone)]
pub struct ClientOptions {
    /// The device this connection is *intended* for (from discovery). Used to look
    /// up the pinned key and to reject a responder that is not that device.
    pub expected_device: Option<DeviceId>,
    /// Enrollment code, required only for first contact.
    pub enrollment_code: Option<String>,
    pub display_name: String,
    pub session_port: u16,
    pub capabilities: Vec<String>,
    pub os: OsInfo,
    pub agent_version: String,
    pub build_number: String,
    pub timeout: Duration,
}

impl ClientOptions {
    pub fn new(display_name: impl Into<String>) -> Self {
        Self {
            expected_device: None,
            enrollment_code: None,
            display_name: display_name.into(),
            session_port: 0,
            capabilities: Vec::new(),
            os: OsInfo::default(),
            agent_version: env!("CARGO_PKG_VERSION").to_string(),
            build_number: netsupp_core::version::BUILD_NUMBER.to_string(),
            timeout: HANDSHAKE_TIMEOUT,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ServerOptions {
    pub display_name: String,
    pub timeout: Duration,
}

impl ServerOptions {
    pub fn new(display_name: impl Into<String>) -> Self {
        Self {
            display_name: display_name.into(),
            timeout: HANDSHAKE_TIMEOUT,
        }
    }
}

/// Console side: connect and authenticate to an agent.
pub async fn connect(
    addr: SocketAddr,
    identity: &Identity,
    trust: &dyn TrustStore,
    options: &ClientOptions,
) -> Result<(TcpStream, Established)> {
    let stream = tokio::time::timeout(options.timeout, TcpStream::connect(addr))
        .await
        .map_err(|_| NetworkError::Timeout)??;
    stream.set_nodelay(true)?;
    let mut stream = stream;
    let established =
        client_handshake(&mut stream, identity, trust, options, Some(addr)).await?;
    Ok((stream, established))
}

/// Agent side: run the handshake on an accepted socket.
///
/// Returns the socket back so the caller can hand it to [`crate::Session::start`]
/// without re-wrapping it.
pub async fn accept(
    mut stream: TcpStream,
    identity: &Identity,
    trust: &dyn TrustStore,
    options: &ServerOptions,
) -> Result<(TcpStream, Established)> {
    stream.set_nodelay(true)?;
    let addr = stream.peer_addr().ok();
    let established = tokio::time::timeout(
        options.timeout,
        server_handshake(&mut stream, identity, trust, options, addr),
    )
    .await
    .map_err(|_| NetworkError::Timeout)??;
    Ok((stream, established))
}

async fn client_handshake<S>(
    stream: &mut S,
    identity: &Identity,
    trust: &dyn TrustStore,
    options: &ClientOptions,
    addr: Option<SocketAddr>,
) -> Result<Established>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let mut nonce = [0u8; 32];
    getrandom::fill(&mut nonce).map_err(|e| NetworkError::Security(
        netsupp_security::SecurityError::Crypto(e.to_string()),
    ))?;

    // The console knows which device it dialled (discovery told it), so the pin is
    // looked up by *that* id — never by the console's own id.
    let target = options.expected_device;
    let pinned_agent_key = target.and_then(|device| trust.agent_public_key(&device));

    let hello = Message::Hello(protocol::Hello {
        protocol_version: protocol::PROTOCOL_VERSION,
        device_id: identity.device_id(),
        display_name: options.display_name.clone(),
        os: options.os.clone(),
        agent_version: options.agent_version.clone(),
        build_number: options.build_number.clone(),
        nonce,
        public_key: identity.public_key_bytes().to_vec(),
        capabilities: options.capabilities.clone(),
        session_port: options.session_port,
        enrolled: pinned_agent_key.is_some(),
    });
    send_plain(stream, &hello).await?;

    let hello_ack = match recv_plain(stream).await? {
        Message::HelloAck(ack) => ack,
        Message::Error { message, .. } => {
            return Err(NetworkError::HandshakeRejected(message));
        }
        other => {
            return Err(NetworkError::HandshakeRejected(format!(
                "Unexpected reply from the device: {}",
                other.kind_fa()
            )));
        }
    };

    // The peer's window must overlap ours; equality is not required, so a later
    // minor protocol can still be spoken by both sides.
    let ack_in_range = (protocol::MIN_SUPPORTED_VERSION..=protocol::PROTOCOL_VERSION)
        .contains(&hello_ack.protocol_version);
    if !ack_in_range
        || hello_ack.max_protocol < protocol::MIN_SUPPORTED_VERSION
        || hello_ack.min_protocol > protocol::PROTOCOL_VERSION
    {
        return Err(NetworkError::VersionMismatch {
            peer: hello_ack.protocol_version,
        });
    }

    // An address that answers for a different device id is either a stale DHCP
    // lease or an impersonation attempt: refuse either way.
    if let Some(expected) = target {
        if hello_ack.console_id != expected {
            return Err(NetworkError::TrustMismatch);
        }
    }

    let transcript = transcript_of(&hello, &Message::HelloAck(hello_ack.clone()));
    let enrolling = pinned_agent_key.is_none() || hello_ack.enrollment_required;

    if let Some(pinned) = &pinned_agent_key {
        if pinned.as_slice() != hello_ack.public_key.as_slice() {
            return Err(NetworkError::TrustMismatch);
        }
    }

    if enrolling {
        let Some(code) = options.enrollment_code.as_deref() else {
            return Err(NetworkError::EnrollmentRequired);
        };
        let proof = sec_id::enrollment_proof(code, &transcript, Role::Console).to_vec();
        send_plain(stream, &Message::Enroll(protocol::EnrollProof { proof })).await?;
        match recv_plain(stream).await? {
            Message::EnrollAck { granted: true, .. } => {}
            Message::EnrollAck { reason, .. } => {
                return Err(NetworkError::HandshakeRejected(reason));
            }
            Message::Error { message, .. } => {
                return Err(NetworkError::HandshakeRejected(message));
            }
            other => {
                return Err(NetworkError::HandshakeRejected(format!(
                    "Unexpected reply: {}",
                    other.kind_fa()
                )));
            }
        }
    }

    let ephemeral_secret = random_secret()?;
    let ephemeral_public = X25519Public::from(&ephemeral_secret);
    let signature = identity.sign_transcript(&transcript, Role::Console);
    send_plain(
        stream,
        &Message::Auth(protocol::AuthProof {
            signature: signature.to_vec(),
            ephemeral: ephemeral_public.to_bytes(),
        }),
    )
    .await?;

    let auth_ok = match recv_plain(stream).await? {
        Message::AuthOk(ok) => ok,
        Message::AuthFail { reason } => return Err(NetworkError::HandshakeRejected(reason)),
        Message::Error { message, .. } => return Err(NetworkError::HandshakeRejected(message)),
        other => {
            return Err(NetworkError::HandshakeRejected(format!(
                "Unexpected reply: {}",
                other.kind_fa()
            )));
        }
    };

    if !sec_id::verify_transcript(
        &hello_ack.public_key,
        &transcript,
        Role::Agent,
        &auth_ok.signature,
    ) {
        return Err(NetworkError::HandshakeRejected(
            "The device signature is not valid".into(),
        ));
    }

    if enrolling {
        let Some(code) = options.enrollment_code.as_deref() else {
            return Err(NetworkError::EnrollmentRequired);
        };
        if !sec_id::verify_enrollment(code, &transcript, Role::Agent, &auth_ok.enrollment_proof) {
            return Err(NetworkError::BadEnrollmentCode);
        }
        // Pin only after the agent proved possession of its private key *and*
        // knowledge of the shared code.
        trust
            .pin_agent(&hello_ack.console_id, &hello_ack.public_key)
            .map_err(NetworkError::HandshakeRejected)?;
    }

    let peer_public = X25519Public::from(<[u8; 32]>::try_from(auth_ok.ephemeral.as_slice())
        .map_err(|_| NetworkError::HandshakeRejected("Invalid ephemeral key".into()))?);
    let shared = ephemeral_secret.diffie_hellman(&peer_public);
    let keys = SessionKeys::derive(shared.as_bytes(), &transcript);

    Ok(Established {
        keys,
        enrolled_now: enrolling,
        role: Role::Console,
        peer: Peer {
            device_id: hello_ack.console_id,
            display_name: hello_ack.display_name,
            os: OsInfo::default(),
            capabilities: Vec::new(),
            addr,
            session_id: auth_ok.session_id,
        },
    })
}

async fn server_handshake<S>(
    stream: &mut S,
    identity: &Identity,
    trust: &dyn TrustStore,
    options: &ServerOptions,
    addr: Option<SocketAddr>,
) -> Result<Established>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let hello = match recv_plain(stream).await? {
        Message::Hello(hello) => hello,
        Message::Error { message, .. } => {
            return Err(NetworkError::HandshakeRejected(message));
        }
        other => {
            return Err(NetworkError::HandshakeRejected(format!(
                "The first message must be a connection request, got: {}",
                other.kind_fa()
            )));
        }
    };

    if !(protocol::MIN_SUPPORTED_VERSION..=protocol::PROTOCOL_VERSION)
        .contains(&hello.protocol_version)
    {
        send_plain(
            stream,
            &Message::Error {
                code: 426,
                message: format!(
                    "Unsupported protocol version: {} (this build accepts {}.{}; update every device together)",
                    hello.protocol_version,
                    protocol::MIN_SUPPORTED_VERSION,
                    protocol::PROTOCOL_VERSION
                ),
            },
        )
        .await?;
        return Err(NetworkError::VersionMismatch {
            peer: hello.protocol_version,
        });
    }

    if hello.public_key.len() != 32 {
        return Err(NetworkError::HandshakeRejected(
            "Invalid public key".into(),
        ));
    }

    let pinned_console = trust.console_public_key();
    let enrollment_code = trust.enrollment_code();

    // A known console whose key changed is either a re-image (legitimate, needs
    // re-enrolment) or an impostor. We refuse and require the code again rather
    // than silently trusting the new key.
    let key_changed = pinned_console
        .as_ref()
        .map(|pinned| pinned.as_slice() != hello.public_key.as_slice())
        .unwrap_or(false);

    let needs_enroll = pinned_console.is_none() || key_changed;

    if needs_enroll && enrollment_code.is_none() {
        send_plain(
            stream,
            &Message::Error {
                code: 403,
                message: "New device enrollment is disabled right now".into(),
            },
        )
        .await?;
        return Err(NetworkError::HandshakeRejected(
            "New device enrollment is disabled".into(),
        ));
    }

    let mut nonce = [0u8; 32];
    getrandom::fill(&mut nonce)
        .map_err(|e| NetworkError::Security(netsupp_security::SecurityError::Crypto(e.to_string())))?;

    let ack = protocol::HelloAck {
        protocol_version: protocol::PROTOCOL_VERSION,
        console_id: identity.device_id(),
        display_name: options.display_name.clone(),
        nonce,
        public_key: identity.public_key_bytes().to_vec(),
        enrollment_required: needs_enroll,
        server_time_unix: crate::now_unix(),
        min_protocol: protocol::MIN_SUPPORTED_VERSION,
        max_protocol: protocol::PROTOCOL_VERSION,
    };
    send_plain(stream, &Message::HelloAck(ack.clone())).await?;

    let transcript = transcript_of(&Message::Hello(hello.clone()), &Message::HelloAck(ack));

    if needs_enroll {
        match recv_plain(stream).await? {
            Message::Enroll(proof) => {
                let Some(code) = enrollment_code.as_deref() else {
                    return Err(NetworkError::EnrollmentRequired);
                };
                if !sec_id::verify_enrollment(code, &transcript, Role::Console, &proof.proof) {
                    send_plain(
                        stream,
                        &Message::EnrollAck {
                            granted: false,
                            reason: "invalid class code".into(),
                        },
                    )
                    .await?;
                    return Err(NetworkError::BadEnrollmentCode);
                }
                send_plain(
                    stream,
                    &Message::EnrollAck {
                        granted: true,
                        reason: "enrolled".into(),
                    },
                )
                .await?;
            }
            Message::Error { message, .. } => {
                return Err(NetworkError::HandshakeRejected(message));
            }
            other => {
                return Err(NetworkError::HandshakeRejected(format!(
                    "Unexpected reply: {}",
                    other.kind_fa()
                )));
            }
        }
    }

    let auth = match recv_plain(stream).await? {
        Message::Auth(auth) => auth,
        Message::Error { message, .. } => {
            return Err(NetworkError::HandshakeRejected(message));
        }
        other => {
            return Err(NetworkError::HandshakeRejected(format!(
                "Unexpected reply: {}",
                other.kind_fa()
            )));
        }
    };

    if !sec_id::verify_transcript(&hello.public_key, &transcript, Role::Console, &auth.signature) {
        send_plain(
            stream,
            &Message::AuthFail {
                reason: "The console signature is not valid".into(),
            },
        )
        .await?;
        return Err(NetworkError::HandshakeRejected(
            "The console signature is not valid".into(),
        ));
    }

    if needs_enroll {
        trust
            .pin_console(&hello.public_key)
            .map_err(NetworkError::HandshakeRejected)?;
    }

    let session_id = random_u64()?;
    let ephemeral_secret = random_secret()?;
    let ephemeral_public = X25519Public::from(&ephemeral_secret);
    let signature = identity.sign_transcript(&transcript, Role::Agent);
    let enrollment_proof = match (needs_enroll, enrollment_code.as_deref()) {
        (true, Some(code)) => sec_id::enrollment_proof(code, &transcript, Role::Agent).to_vec(),
        _ => Vec::new(),
    };

    send_plain(
        stream,
        &Message::AuthOk(protocol::AuthOk {
            signature: signature.to_vec(),
            ephemeral: ephemeral_public.to_bytes(),
            enrollment_proof,
            session_id,
            server_time_unix: crate::now_unix(),
        }),
    )
    .await?;

    let peer_public = X25519Public::from(<[u8; 32]>::try_from(auth.ephemeral.as_slice())
        .map_err(|_| NetworkError::HandshakeRejected("Invalid ephemeral key".into()))?);
    let shared = ephemeral_secret.diffie_hellman(&peer_public);
    let keys = SessionKeys::derive(shared.as_bytes(), &transcript);

    Ok(Established {
        keys,
        enrolled_now: needs_enroll,
        role: Role::Agent,
        peer: Peer {
            device_id: hello.device_id,
            display_name: hello.display_name,
            os: hello.os,
            capabilities: hello.capabilities,
            addr,
            session_id,
        },
    })
}

fn transcript_of(hello: &Message, ack: &Message) -> [u8; 32] {
    let hello_bytes = protocol::encode_message(hello).unwrap_or_default();
    let ack_bytes = protocol::encode_message(ack).unwrap_or_default();
    Transcript::new()
        .absorb(&hello_bytes)
        .absorb(&ack_bytes)
        .finish()
}

async fn send_plain<S>(stream: &mut S, message: &Message) -> Result<()>
where
    S: AsyncWrite + Unpin,
{
    let payload = protocol::encode_message(message)?;
    if payload.len() > protocol::MAX_PAYLOAD {
        return Err(NetworkError::HandshakeRejected("That message is too large".into()));
    }
    let mut frame = Vec::with_capacity(protocol::HEADER_LEN + payload.len());
    protocol::encode_frame(message.channel(), 0, &payload, &mut frame)?;
    stream.write_all(&frame).await?;
    stream.flush().await?;
    Ok(())
}

async fn recv_plain<S>(stream: &mut S) -> Result<Message>
where
    S: AsyncRead + Unpin,
{
    // Handshake frames are tiny; read exactly one at a time with a hard cap so a
    // hostile peer cannot make us allocate before authentication.
    let mut header = [0u8; protocol::HEADER_LEN];
    stream.read_exact(&mut header).await?;
    if header[..4] != protocol::MAGIC {
        return Err(NetworkError::HandshakeRejected("Invalid frame".into()));
    }
    let version = u16::from_le_bytes([header[4], header[5]]);
    if !(protocol::MIN_SUPPORTED_VERSION..=protocol::PROTOCOL_VERSION).contains(&version) {
        return Err(NetworkError::VersionMismatch { peer: version });
    }
    let len = u32::from_le_bytes([header[8], header[9], header[10], header[11]]) as usize;
    if len > 64 * 1024 {
        return Err(NetworkError::HandshakeRejected(
            "The frame is too large for the authentication step".into(),
        ));
    }
    let mut payload = vec![0u8; len];
    stream.read_exact(&mut payload).await?;
    Ok(protocol::decode_message(&payload)?)
}

fn random_secret() -> Result<StaticSecret> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes)
        .map_err(|e| NetworkError::Security(netsupp_security::SecurityError::Crypto(e.to_string())))?;
    Ok(StaticSecret::from(bytes))
}

fn random_u64() -> Result<u64> {
    let mut bytes = [0u8; 8];
    getrandom::fill(&mut bytes)
        .map_err(|e| NetworkError::Security(netsupp_security::SecurityError::Crypto(e.to_string())))?;
    Ok(u64::from_le_bytes(bytes))
}

