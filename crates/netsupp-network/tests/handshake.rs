//! End-to-end handshake and session tests over real loopback TCP.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use netsupp_core::DeviceId;
use netsupp_network::handshake::{ClientOptions, ServerOptions};
use netsupp_network::{NetworkError, Session, accept, connect};
use netsupp_protocol::{AgentCommand, CommandRequest, CommandResult, Message, NoticeLevel};
use netsupp_security::{Identity, TrustStore};
use tokio::net::TcpListener;

/// Minimal in-memory trust store used by both roles.
#[derive(Default)]
struct TestTrust {
    console_key: Mutex<Option<Vec<u8>>>,
    agents: Mutex<HashMap<DeviceId, Vec<u8>>>,
    authorized: Mutex<Vec<DeviceId>>,
    code: Mutex<Option<String>>,
}

impl TrustStore for TestTrust {
    fn console_public_key(&self) -> Option<Vec<u8>> {
        self.console_key.lock().unwrap().clone()
    }

    fn agent_public_key(&self, device: &DeviceId) -> Option<Vec<u8>> {
        self.agents.lock().unwrap().get(device).cloned()
    }

    fn is_authorized(&self, device: &DeviceId) -> bool {
        self.authorized.lock().unwrap().contains(device)
    }

    fn pin_agent(&self, device: &DeviceId, public_key: &[u8]) -> Result<(), String> {
        self.agents
            .lock()
            .unwrap()
            .insert(*device, public_key.to_vec());
        self.authorized.lock().unwrap().push(*device);
        Ok(())
    }

    fn pin_console(&self, public_key: &[u8]) -> Result<(), String> {
        *self.console_key.lock().unwrap() = Some(public_key.to_vec());
        Ok(())
    }

    fn enrollment_code(&self) -> Option<String> {
        self.code.lock().unwrap().clone()
    }
}

#[tokio::test]
async fn agent_accepts_handshake_and_serves_a_command() {
    let agent_id = Identity::generate().unwrap();
    let console_id = Identity::generate().unwrap();
    let agent_trust = Arc::new(TestTrust::default());
    *agent_trust.code.lock().unwrap() = Some("ABC123".into());

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();

    let agent_device = agent_id.device_id();
    let agent_trust_for_task = agent_trust.clone();
    let agent_task = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let (stream, established) = accept(
            stream,
            &agent_id,
            agent_trust_for_task.as_ref(),
            &ServerOptions::new("Lab console"),
        )
        .await
        .expect("agent handshake");
        assert!(established.enrolled_now, "first contact must enroll");

        let mut session = Session::start(stream, established);
        while let Some(message) = session.recv().await {
            match message {
                Message::Command(request) => {
                    assert_eq!(request.id, 42);
                    assert_eq!(request.command, AgentCommand::Ping);
                    session
                        .send(Message::CommandResult(CommandResult {
                            id: request.id,
                            ok: true,
                            detail: "done".into(),
                        }))
                        .await
                        .unwrap();
                }
                Message::Notice { level, text } => {
                    assert_eq!(level, NoticeLevel::Info);
                    assert!(!text.is_empty());
                }
                _ => {}
            }
        }
    });

    let console_trust = Arc::new(TestTrust::default());
    *console_trust.code.lock().unwrap() = Some("ABC123".into());

    let mut options = ClientOptions::new("Teacher console");
    options.enrollment_code = Some("ABC123".into());
    options.expected_device = Some(agent_device);

    let (stream, established) = connect(addr, &console_id, console_trust.as_ref(), &options)
        .await
        .expect("console connects");
    assert!(established.enrolled_now);
    assert_eq!(established.peer.device_id, agent_device);

    let mut session = Session::start(stream, established);
    session
        .send(Message::Command(CommandRequest {
            id: 42,
            command: AgentCommand::Ping,
        }))
        .await
        .unwrap();

    let reply = tokio::time::timeout(Duration::from_secs(5), session.recv())
        .await
        .expect("reply within timeout")
        .expect("session open");
    match reply {
        Message::CommandResult(result) => {
            assert!(result.ok);
            assert_eq!(result.id, 42);
        }
        other => panic!("unexpected reply: {other:?}"),
    }

    session.close();
    agent_task.await.unwrap();
}


#[tokio::test]
async fn wrong_enrollment_code_is_rejected() {
    let agent_id = Identity::generate().unwrap();
    let console_id = Identity::generate().unwrap();
    let agent_trust = Arc::new(TestTrust::default());
    *agent_trust.code.lock().unwrap() = Some("ABC123".into());

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let agent_trust_task = agent_trust.clone();
    let agent_task = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let _ = accept(
            stream,
            &agent_id,
            agent_trust_task.as_ref(),
            &ServerOptions::new("Console"),
        )
        .await;
    });

    let console_trust = Arc::new(TestTrust::default());
    *console_trust.code.lock().unwrap() = Some("WRONG1".into());
    let mut options = ClientOptions::new("Console");
    options.enrollment_code = Some("WRONG1".into());

    let result = connect(addr, &console_id, console_trust.as_ref(), &options).await;
    assert!(
        matches!(
            result,
            Err(NetworkError::HandshakeRejected(_)) | Err(NetworkError::BadEnrollmentCode)
        ),
        "expected rejection, got {:?}",
        result.err().map(|e| e.to_string())
    );
    assert!(agent_trust.console_public_key().is_none(), "must not pin a failed peer");
    let _ = agent_task.await;
}

#[tokio::test]
async fn pinned_peers_reconnect_without_a_code() {
    let agent_id = Identity::generate().unwrap();
    let agent_key = agent_id.export();
    let console_id = Identity::generate().unwrap();
    let agent_trust = Arc::new(TestTrust::default());
    *agent_trust.code.lock().unwrap() = Some("ABC123".into());
    let console_trust = Arc::new(TestTrust::default());
    *console_trust.code.lock().unwrap() = Some("ABC123".into());

    // First contact: enrollment.
    {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let trust = agent_trust.clone();
        let console_device = console_id.device_id();
        let key_for_task = agent_key.clone();
        let task = tokio::spawn(async move {
            let agent = Identity::import(&key_for_task).unwrap();
            let (stream, _) = listener.accept().await.unwrap();
            let (stream, established) = accept(stream, &agent, trust.as_ref(), &ServerOptions::new("c"))
                .await
                .unwrap();
            assert!(established.enrolled_now);
            assert_eq!(established.peer.device_id, console_device);
            let session = Session::start(stream, established);
            tokio::time::sleep(Duration::from_millis(150)).await;
            session.close();
        });

        let mut options = ClientOptions::new("Console");
        options.enrollment_code = Some("ABC123".into());
        options.expected_device = Some(agent_id.device_id());
        let (stream, established) = connect(addr, &console_id, console_trust.as_ref(), &options)
            .await
            .unwrap();
        // The console pinned the agent key during enrollment.
        assert!(console_trust
            .agent_public_key(&agent_id.device_id())
            .is_some());
        Session::start(stream, established);
        let _ = tokio::time::timeout(Duration::from_secs(3), task).await;
    }

    // Second contact: both sides pinned, no code anywhere.
    *agent_trust.code.lock().unwrap() = None;
    *console_trust.code.lock().unwrap() = None;

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let trust = agent_trust.clone();
    let task = tokio::spawn(async move {
        let agent = Identity::import(&agent_key).unwrap();
        let (stream, _) = listener.accept().await.unwrap();
        let (stream, established) = accept(stream, &agent, trust.as_ref(), &ServerOptions::new("c"))
            .await
            .expect("pinned reconnect");
        assert!(!established.enrolled_now);
        let session = Session::start(stream, established);
        tokio::time::sleep(Duration::from_millis(100)).await;
        session.close();
    });

    let mut options = ClientOptions::new("Console");
    options.expected_device = Some(agent_id.device_id());
    let (stream, established) = connect(addr, &console_id, console_trust.as_ref(), &options)
        .await
        .expect("reconnect without a code");
    assert!(!established.enrolled_now);
    Session::start(stream, established);
    let _ = tokio::time::timeout(Duration::from_secs(3), task).await;
}

#[tokio::test]
async fn changed_agent_key_is_refused() {
    let agent_id = Identity::generate().unwrap();
    let agent_device = agent_id.device_id();
    let console_id = Identity::generate().unwrap();
    let agent_trust = Arc::new(TestTrust::default());
    *agent_trust.code.lock().unwrap() = Some("ABC123".into());

    // Pretend the console previously pinned a *different* key for this device.
    let console_trust = Arc::new(TestTrust::default());
    console_trust
        .pin_agent(&agent_id.device_id(), &[9u8; 32])
        .unwrap();
    *console_trust.code.lock().unwrap() = Some("ABC123".into());

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let agent_key = agent_id.export();
    let task = tokio::spawn(async move {
        let agent = Identity::import(&agent_key).unwrap();
        let (stream, _) = listener.accept().await.unwrap();
        let _ = accept(stream, &agent, agent_trust.as_ref(), &ServerOptions::new("c")).await;
    });

    let mut options = ClientOptions::new("Console");
    options.enrollment_code = Some("ABC123".into());
    options.expected_device = Some(agent_device);
    let result = connect(addr, &console_id, console_trust.as_ref(), &options).await;
    assert!(
        matches!(result, Err(NetworkError::TrustMismatch)),
        "expected TrustMismatch"
    );
    let _ = task.await;
}
