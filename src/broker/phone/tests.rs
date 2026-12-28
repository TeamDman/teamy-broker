use super::preview_hub::PreviewHub;
use super::runtime_guard::RuntimeGuard;
use super::store::Record;
use super::store::Store;
use super::*;
use crate::broker::approval::Approval;
use crate::broker::approval_decision::ApprovalDecision;
use crate::broker::credential_grant::CredentialGrant;
use crate::broker::engine::Engine;
use crate::broker::grants::ApprovalDuration;
use crate::broker::grants::GrantStore;
use crate::broker::lease::Lease;
use crate::broker::preferences::MaxGrantDurationSeconds;
use crate::broker::preferences::UserPreferences;
use crate::broker::publication_gate::PublicationGate;
use crate::broker::server;
use crate::broker::shared_preview::SharedPreviewHub;
use crate::broker::signing::p256_cosignature::test_support::EphemeralP256Cosigner;
use crate::broker::synthetic_credential_fixture;
use crate::broker::synthetic_credential_fixture::INPUT;
use crate::broker::synthetic_credential_fixture::PROVIDER;
use crate::broker::work_guard::WorkGuard;
use crate::paths::AppHome;
use crate::platform::pipe_security;
use crate::protocol::AcquireRequest;
use crate::protocol::ApprovalPreviewDisposition;
use crate::protocol::Backend;
use crate::protocol::CAPABILITIES;
use crate::protocol::Hello;
use crate::protocol::LEASE_MILLIS;
use crate::protocol::Request;
use crate::protocol::SharedPreviewSnapshot;
use crate::protocol::SignedUpdateManifest;
use crate::protocol::VERSION;
use crate::protocol::pairing_comparison::PairingCode;
use crate::protocol::phone_status::PhoneConnectionState;
use crate::protocol::phone_status::PhoneDiagnostic;
use crate::protocol::phone_status::PhoneFailureCategory;
use crate::protocol::phone_status::PhonePhase;
use crate::protocol::phone_status::PhoneRuntimeState;
use crate::protocol::phone_status::PhoneTransportKind;
use crate::protocol::wire;
use crate::sdk::Client;
use ::time::Duration as CalendarDuration;
use ::time::OffsetDateTime;
use message::Message;
use rustls::crypto::ring;
use rustls::pki_types::CertificateDer;
use rustls::pki_types::PrivatePkcs8KeyDer;
use rustls::pki_types::ServerName;
use rustls::version::TLS13;
use std::env;
use std::fs;
use std::future;
use std::io::Error as IoError;
use std::io::ErrorKind;
use std::iter;
use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::AtomicU8;
use std::sync::atomic::Ordering;
use std::time::Instant;
use tokio::io;
use tokio::io::AsyncReadExt;
use tokio::io::AsyncWriteExt;
use tokio::io::DuplexStream;
use tokio::net::TcpListener;
use tokio::net::TcpStream;
use tokio::net::windows::named_pipe::NamedPipeServer;
use tokio::sync::oneshot;
use tokio::task;
use tokio::task::JoinHandle;
use tokio::time;
use tokio_rustls::client::TlsStream;
pub(super) struct Fixture(PathBuf, Arc<SharedPreviewHub>);
impl Fixture {
    pub(super) fn new() -> Self {
        let dir = env::temp_dir().join(format!("teamy-phone-test-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&dir).unwrap();
        Self(
            dir.join("identity.dpapi"),
            Arc::new(SharedPreviewHub::default()),
        )
    }
    pub(super) fn controller(&self) -> Arc<Controller> {
        let store = Store(self.0.clone());
        let record = store.load().unwrap();
        let preferences_home = self.0.parent().map(|dir| AppHome(dir.to_path_buf()));
        Arc::new(Controller {
            store,
            preferences_home,
            hub: PreviewHub::Isolated(Arc::clone(&self.1)),
            credential_hub: PreviewHub::Isolated(Arc::new(SharedPreviewHub::default())),
            signing_hub: signing_hub::SigningHub::default(),
            cosign_hub: cosign_hub::CosignHub::default(),
            record: Mutex::new(record),
            pair_until: Mutex::new(None),
            confirmation: Mutex::new(None),
            permission: Mutex::new(None),
            connected: AtomicBool::new(false),
            listener: AtomicBool::new(false),
            runtime: AtomicU8::new(0),
            actor_active: AtomicBool::new(false),
            diagnostic: Mutex::new(PhoneDiagnostic::default()),
        })
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
        let _ = fs::remove_dir(self.0.parent().unwrap());
    }
}
fn phone() -> (Vec<u8>, Vec<u8>) {
    let key = rcgen::KeyPair::generate().unwrap();
    let mut params = rcgen::CertificateParams::new(vec!["phone.invalid".into()]).unwrap();
    params.not_before = OffsetDateTime::now_utc() - CalendarDuration::days(1);
    params.key_usages = vec![rcgen::KeyUsagePurpose::DigitalSignature];
    let cert = params.self_signed(&key).unwrap();
    (cert.der().to_vec(), key.serialize_der())
}

#[test]
fn fresh_enrollment_replaces_the_revoked_identity() {
    let fixture = Fixture::new();
    let controller = fixture.controller();
    controller.arm().unwrap();
    let first = controller.record().unwrap().unwrap();
    controller.revoke().unwrap();
    controller.arm().unwrap();
    let second = controller.record().unwrap().unwrap();
    assert_ne!(first.generation, second.generation);
    assert_ne!(first.certificate, second.certificate);
    assert_ne!(first.private_key, second.private_key);
    let (certificate, _) = phone();
    drop(
        controller
            .enroll(&first.generation, &certificate)
            .unwrap_err(),
    );
    controller.enroll(&second.generation, &certificate).unwrap();
}
#[test]
fn protected_relationship_survives_restart_and_revoke() {
    let fixture = Fixture::new();
    let controller = fixture.controller();
    assert!(!controller.status().unwrap().paired);
    controller.arm().unwrap();
    let record = controller.record().unwrap().unwrap();
    let (certificate, _key) = phone();
    controller.enroll(&record.generation, &certificate).unwrap();
    let encrypted = fs::read(&fixture.0).unwrap();
    assert!(
        !encrypted
            .windows(record.private_key.len())
            .any(|w| w == record.private_key)
    );
    let restarted = fixture.controller();
    assert!(
        restarted
            .authorized(&record.generation, &certificate)
            .unwrap()
    );
    drop(restarted.arm().unwrap_err());
    restarted.revoke().unwrap();
    assert!(
        !restarted
            .authorized(&record.generation, &certificate)
            .unwrap()
    );
    assert!(!fixture.controller().status().unwrap().paired);
    fs::write(&fixture.0, b"tampered").unwrap();
    drop(Store(fixture.0.clone()).load().unwrap_err());
}
#[test]
fn strict_scope_version_sequence_session_and_preview_allowlist() {
    let mut message = Message {
        version: 1,
        scope: SCOPE.into(),
        session_id: "session".into(),
        sequence: 1,
        operation: "poll".into(),
        request_id: None,
        decision: None,
        duration_seconds: None,
        cosigner_spki_b64: None,
        cosignature_b64: None,
        includes_pfx: None,
    };
    message.validate("session", 1).unwrap();
    drop(message.validate("another-session", 1).unwrap_err());
    drop(message.validate("session", 2).unwrap_err());
    message.version = 2;
    drop(message.validate("session", 1).unwrap_err());
    message.version = 1;
    message.scope = "vault".into();
    drop(message.validate("session", 1).unwrap_err());
    message.scope = SCOPE.into();
    message.operation = "acquire".into();
    drop(message.validate("session", 1).unwrap_err());
    message.operation = "decide".into();
    message.request_id = Some(uuid::Uuid::new_v4().to_string());
    message.decision = Some("approve".into());
    message.validate("session", 1).unwrap();
    message.decision = Some("send-credential".into());
    drop(message.validate("session", 1).unwrap_err());
}
fn client_config(record: &Record, certificate: Vec<u8>, key: Vec<u8>) -> rustls::ClientConfig {
    let mut roots = rustls::RootCertStore::empty();
    roots
        .add(CertificateDer::from(record.certificate.clone()))
        .unwrap();
    rustls::ClientConfig::builder_with_provider(Arc::new(ring::default_provider()))
        .with_protocol_versions(&[&TLS13])
        .unwrap()
        .with_root_certificates(roots)
        .with_client_auth_cert(
            vec![CertificateDer::from(certificate)],
            PrivatePkcs8KeyDer::from(key).into(),
        )
        .unwrap()
}
async fn connect(
    controller: Arc<Controller>,
    record: Record,
    certificate: Vec<u8>,
    key: Vec<u8>,
) -> eyre::Result<(TlsStream<TcpStream>, JoinHandle<eyre::Result<()>>)> {
    let config = client_config(&record, certificate, key);
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let client = TcpStream::connect(listener.local_addr()?).await?;
    let (server, _) = listener.accept().await?;
    drop(listener);
    let task = tokio::spawn(transport::test_connection(server, controller, record));
    let tls = tokio_rustls::TlsConnector::from(Arc::new(config))
        .connect(ServerName::IpAddress(Ipv4Addr::LOCALHOST.into()), client)
        .await?;
    Ok((tls, task))
}
async fn send(
    tls: &mut TlsStream<TcpStream>,
    session: &str,
    sequence: u64,
    id: Option<String>,
    decision: Option<&str>,
) -> eyre::Result<message::Reply> {
    let message = message::Message {
        version: 1,
        scope: SCOPE.into(),
        session_id: session.into(),
        sequence,
        operation: if id.is_some() { "decide" } else { "poll" }.into(),
        request_id: id,
        decision: decision.map(str::to_string),
        duration_seconds: None,
        cosigner_spki_b64: None,
        cosignature_b64: None,
        includes_pfx: None,
    };
    wire::write(tls, &message).await?;
    tls.flush().await?;
    wire::read(tls).await
}
#[tokio::test]
async fn tls_reconnect_reconcile_stale_replay_and_live_revocation() -> eyre::Result<()> {
    let fixture = Fixture::new();
    let controller = fixture.controller();
    controller.arm()?;
    let initial = controller.record()?.unwrap();
    let (cert, key) = phone();
    controller.enroll(&initial.generation, &cert)?;
    let record = controller.record()?.unwrap();
    let (mut tls, task) = connect(
        Arc::clone(&controller),
        record.clone(),
        cert.clone(),
        key.clone(),
    )
    .await?;
    let hello: message::Reply = wire::read(&mut tls).await?;
    let hub = &fixture.1;
    approve_then_reconcile(&mut tls, &hello.session_id, hub).await?;
    drop(tls);
    drop(task.await?.unwrap_err());
    let restarted = fixture.controller();
    let (mut tls, task) = connect(
        Arc::clone(&restarted),
        restarted.record()?.unwrap(),
        cert.clone(),
        key.clone(),
    )
    .await?;
    let next: message::Reply = wire::read(&mut tls).await?;
    assert_ne!(hello.session_id, next.session_id);
    assert!(next.pending.is_none());
    let request = hub.begin(Arc::new(AtomicBool::new(false)))?;
    let pending = send(&mut tls, &next.session_id, 1, None, None)
        .await?
        .pending
        .unwrap();
    hub.decide(&pending.request_id, ApprovalPreviewDisposition::DeniedTest)?;
    assert!(
        send(&mut tls, &next.session_id, 2, None, None)
            .await?
            .pending
            .is_none()
    );
    assert_eq!(
        request.outcome(),
        Some(ApprovalPreviewDisposition::DeniedTest)
    );
    drop(
        send(&mut tls, &hello.session_id, 3, None, None)
            .await
            .unwrap_err(),
    );
    drop(task.await?.unwrap_err());
    let (mut tls, task) = connect(
        Arc::clone(&restarted),
        restarted.record()?.unwrap(),
        cert.clone(),
        key,
    )
    .await?;
    let final_hello: message::Reply = wire::read(&mut tls).await?;
    restarted.revoke()?;
    drop(
        send(&mut tls, &final_hello.session_id, 1, None, None)
            .await
            .unwrap_err(),
    );
    drop(task.await?.unwrap_err());
    restarted.revoke()?;
    assert!(!restarted.authorized(&initial.generation, &cert)?);
    Ok(())
}

#[tokio::test]
async fn unpaired_revoked_and_different_certificate_rejected() -> eyre::Result<()> {
    let fixture = Fixture::new();
    let controller = fixture.controller();
    controller.arm()?;
    let initial = controller.record()?.unwrap();
    drop(
        super::identity::acceptor(&initial)
            .err()
            .expect("unpaired rejection"),
    );
    let (cert, key) = phone();
    controller.enroll(&initial.generation, &cert)?;
    let (other_cert, other_key) = phone();
    let (mut tls, task) = connect(
        Arc::clone(&controller),
        controller.record()?.unwrap(),
        other_cert,
        other_key,
    )
    .await?;
    let response: eyre::Result<message::Reply> = wire::read(&mut tls).await;
    drop(response.unwrap_err());
    drop(task.await?.unwrap_err());
    controller.revoke()?;
    drop(
        super::identity::acceptor(&controller.record()?.unwrap())
            .err()
            .expect("revoked rejection"),
    );
    assert!(!controller.authorized(&initial.generation, &cert)?);
    drop(key);
    Ok(())
}

async fn approve_then_reconcile(
    tls: &mut TlsStream<TcpStream>,
    session: &str,
    hub: &SharedPreviewHub,
) -> eyre::Result<()> {
    let request = hub.begin(Arc::new(AtomicBool::new(false)))?;
    let pending = send(tls, session, 1, None, None).await?.pending.unwrap();
    assert_eq!(
        send(
            tls,
            session,
            2,
            Some(pending.request_id.clone()),
            Some("approve")
        )
        .await?
        .accepted,
        Some(true)
    );
    assert_eq!(
        request.outcome(),
        Some(ApprovalPreviewDisposition::ApprovedTest)
    );
    assert_eq!(
        send(
            tls,
            session,
            3,
            Some(pending.request_id.clone()),
            Some("deny")
        )
        .await?
        .accepted,
        Some(false)
    );
    assert!(send(tls, session, 4, None, None).await?.pending.is_none());
    Ok(())
}

#[tokio::test]
async fn offline_pending_survives_connection_loss_but_cancellation_reconciles() -> eyre::Result<()>
{
    let fixture = Fixture::new();
    let controller = fixture.controller();
    controller.arm()?;
    let initial = controller.record()?.unwrap();
    let (cert, key) = phone();
    controller.enroll(&initial.generation, &cert)?;
    let cancellation = Arc::new(AtomicBool::new(false));
    let request = fixture.1.begin(Arc::clone(&cancellation))?;
    let (mut tls, task) = connect(
        Arc::clone(&controller),
        controller.record()?.unwrap(),
        cert.clone(),
        key.clone(),
    )
    .await?;
    let hello: message::Reply = wire::read(&mut tls).await?;
    let pending = hello.pending.unwrap();
    let remaining = pending.expires_unix_ms - wire::unix_ms()?;
    assert!(remaining > 0 && remaining <= 60000);
    drop(tls);
    drop(task.await?.unwrap_err());
    assert!(request.outcome().is_none());
    assert_eq!(fixture.1.snapshot().unwrap().request_id, pending.request_id);
    let restarted = fixture.controller();
    let (mut tls, task) = connect(
        Arc::clone(&restarted),
        restarted.record()?.unwrap(),
        cert,
        key,
    )
    .await?;
    let next: message::Reply = wire::read(&mut tls).await?;
    assert_eq!(next.pending.unwrap().request_id, pending.request_id);
    cancellation.store(true, Ordering::Release);
    assert!(
        send(&mut tls, &next.session_id, 1, None, None)
            .await?
            .pending
            .is_none()
    );
    assert_eq!(
        send(
            &mut tls,
            &next.session_id,
            2,
            Some(pending.request_id),
            Some("approve")
        )
        .await?
        .accepted,
        Some(false)
    );
    assert_eq!(
        request.outcome(),
        Some(ApprovalPreviewDisposition::Cancelled)
    );
    drop(tls);
    drop(task.await?.unwrap_err());
    Ok(())
}

#[tokio::test]
async fn listener_guard_clears_status_on_error_and_abort() -> eyre::Result<()> {
    let fixture = Fixture::new();
    let controller = fixture.controller();
    controller.listener.store(true, Ordering::Release);
    controller.connected.store(true, Ordering::Release);
    let result = super::resident::guarded(Arc::clone(&controller), async {
        eyre::bail!("injected accept failure");
    })
    .await;
    drop(result.unwrap_err());
    assert!(!controller.status()?.listener);
    assert_eq!(
        controller.status()?.connection,
        PhoneConnectionState::Disconnected
    );
    let (ready, observed) = oneshot::channel();
    let owned = Arc::clone(&controller);
    let task = tokio::spawn(super::resident::guarded(
        Arc::clone(&controller),
        async move {
            owned.listener.store(true, Ordering::Release);
            owned.connected.store(true, Ordering::Release);
            let _ = ready.send(());
            future::pending().await
        },
    ));
    observed.await?;
    task.abort();
    assert!(task.await.unwrap_err().is_cancelled());
    assert!(!controller.status()?.listener);
    assert_eq!(
        controller.status()?.connection,
        PhoneConnectionState::Disconnected
    );
    Ok(())
}
#[test]
fn runtime_guard_retains_failure_and_releases_actor_ownership() {
    let fixture = Fixture::new();
    let controller = fixture.controller();
    controller.actor_active.store(true, Ordering::Release);
    let guard = RuntimeGuard::new(Arc::clone(&controller));
    controller.runtime.store(3, Ordering::Release);
    controller.listener.store(true, Ordering::Release);
    controller.connected.store(true, Ordering::Release);
    drop(guard);
    assert_eq!(
        controller.status().unwrap().runtime,
        PhoneRuntimeState::Failed
    );
    assert!(!controller.status().unwrap().listener);
    assert!(!controller.actor_active.load(Ordering::Acquire));
    drop(controller.arm().unwrap_err());
}

#[test]
fn enrollment_window_is_five_minutes_without_renewal_or_double_arm() {
    let fixture = Fixture::new();
    let controller = fixture.controller();
    controller.arm().unwrap();
    let deadline = controller.pair_until.lock().unwrap().unwrap();
    let remaining = deadline.saturating_duration_since(Instant::now());
    assert!(remaining > Duration::from_secs(299) && remaining <= ENROLLMENT_WINDOW);
    drop(controller.arm().unwrap_err());
    assert_eq!(controller.pair_until.lock().unwrap().unwrap(), deadline);
    *controller.pair_until.lock().unwrap() = Some(Instant::now());
    assert!(!controller.pairing_live().unwrap());
    let record = controller.record().unwrap().unwrap();
    let (cert, _) = phone();
    drop(controller.enroll(&record.generation, &cert).unwrap_err());
}

#[test]
fn diagnostic_failure_is_static_bounded_and_survives_next_attempt() {
    let fixture = Fixture::new();
    let controller = fixture.controller();
    let attempt = diagnostic::Attempt::begin(Arc::clone(&controller));
    controller.phase(PhonePhase::TlsHandshake);
    controller.failure(PhoneFailureCategory::CertificateUnknownIssuer);
    attempt.finish(false);
    let first = controller
        .status()
        .unwrap()
        .diagnostic
        .last_failure
        .unwrap();
    assert_eq!(
        first.category,
        PhoneFailureCategory::CertificateUnknownIssuer
    );
    let next = diagnostic::Attempt::begin(Arc::clone(&controller));
    assert_eq!(
        controller
            .status()
            .unwrap()
            .diagnostic
            .last_failure
            .unwrap()
            .attempt,
        first.attempt
    );
    controller.phase(PhonePhase::TlsHandshake);
    next.finish(false);
    let status = controller.status().unwrap().diagnostic;
    assert_eq!(
        status.last_failure.unwrap().category,
        PhoneFailureCategory::Unavailable
    );
    assert!(status.last_failure.unwrap().attempt > first.attempt);
    assert!(facet_json::to_string(&status).unwrap().len() < 512);
    let error = IoError::other(rustls::Error::InvalidCertificate(
        rustls::CertificateError::InvalidPurpose,
    ));
    assert_eq!(
        diagnostic::tls_category(&error),
        PhoneFailureCategory::CertificateInvalidPurpose
    );
}

#[test]
fn phone_hello_has_explicit_null_fields_required_by_android() {
    let reply = message::Reply {
        version: 1,
        scope: SCOPE.into(),
        session_id: uuid::Uuid::nil().to_string(),
        sequence: 0,
        pending: None,
        accepted: None,
    };
    let json = facet_json::to_string(&reply).unwrap();
    assert!(json.contains("\"pending\":null"));
    assert!(json.contains("\"accepted\":null"));
}

#[tokio::test]
async fn request_bound_supply_binary_tls_frame_and_one_use_permission() -> eyre::Result<()> {
    let fixture = Fixture::new();
    let controller = fixture.controller();
    controller.arm()?;
    let initial = controller.record()?.unwrap();
    let (cert, key) = phone();
    controller.enroll(&initial.generation, &cert)?;
    *controller.pair_until.lock().unwrap() = None;
    let request = AcquireRequest {
        account: "Synthetic".into(),
        secret_ref: "op://Synthetic/Dummy/token".into(),
        requesting_app: "synthetic-discord".into(),
        purpose: "dummy read-only messages".into(),
        destination: "https://discord.invalid/dummy".into(),
        backend: Backend::Memory,
    };
    assert!(controller.claim_permission(&request)?.is_none());
    controller.authorize_once(request.clone(), true)?;
    let granted = controller.claim_permission(&request)?.unwrap();
    assert!(granted.supply);
    assert!(controller.claim_permission(&request)?.is_none());
    let shared = granted.begin(request, 1, Arc::new(AtomicBool::new(false)))?;
    let record = controller.record()?.unwrap();
    let (mut tls, task) = connect(Arc::clone(&controller), record, cert, key).await?;
    let hello: message::Reply = wire::read(&mut tls).await?;
    let pending = hello.pending.unwrap();
    assert!(pending.credential.is_some());
    let message = message::Message {
        version: 1,
        scope: SCOPE.into(),
        session_id: hello.session_id.clone(),
        sequence: 1,
        operation: "supply".into(),
        request_id: Some(pending.request_id.clone()),
        decision: None,
        duration_seconds: None,
        cosigner_spki_b64: None,
        cosignature_b64: None,
        includes_pfx: None,
    };
    wire::write(&mut tls, &message).await?;
    wire::write_secret(&mut tls, b"synthetic-tls-value").await?;
    let reply: message::Reply = wire::read(&mut tls).await?;
    assert_eq!(reply.accepted, Some(true));
    assert!(reply.pending.is_none());
    assert_eq!(&*shared.take_supply().unwrap(), b"synthetic-tls-value");
    let stale = message::Message {
        sequence: 2,
        ..message
    };
    wire::write(&mut tls, &stale).await?;
    wire::write_secret(&mut tls, b"late-synthetic").await?;
    let reply: message::Reply = wire::read(&mut tls).await?;
    assert_eq!(reply.accepted, Some(false));
    assert!(shared.take_supply().is_none());
    drop(tls);
    drop(task.await?.unwrap_err());
    Ok(())
}

use crate::broker::engine::tests::shared_approval as granted_approval;
use crate::broker::engine::tests::support as credential_support;
fn credential_fixture() -> eyre::Result<(Fixture, Arc<Controller>, AcquireRequest)> {
    let fixture = Fixture::new();
    let controller = fixture.controller();
    controller.arm()?;
    let initial = controller.record()?.unwrap();
    let (cert, _key) = phone();
    controller.enroll(&initial.generation, &cert)?;
    *controller.pair_until.lock().unwrap() = None;
    let request = AcquireRequest {
        account: "Synthetic".into(),
        secret_ref: "op://Synthetic/Dummy/token".into(),
        requesting_app: "synthetic-discord".into(),
        purpose: "synthetic race".into(),
        destination: "https://discord.invalid/dummy".into(),
        backend: Backend::Memory,
    };
    Ok((fixture, controller, request))
}
#[test]
fn revoke_after_consumption_before_request_creation_rejects_grant() -> eyre::Result<()> {
    let (_fixture, controller, request) = credential_fixture()?;
    controller.authorize_once(request.clone(), true)?;
    let grant = controller.claim_permission(&request)?.unwrap();
    controller.revoke()?;
    drop(
        grant
            .begin(request, 1, Arc::new(AtomicBool::new(false)))
            .unwrap_err(),
    );
    assert!(controller.credential_hub().snapshot().is_none());
    Ok(())
}
async fn reject_late_publication(revoke: bool) -> eyre::Result<()> {
    let (_fixture, controller, request) = credential_fixture()?;
    controller.authorize_once(request.clone(), true)?;
    let grant = controller.claim_permission(&request)?.unwrap();
    let cancel = Arc::new(AtomicBool::new(false));
    let shared = grant.begin(request.clone(), 1, Arc::clone(&cancel))?;
    assert!(shared.supply(zeroize::Zeroizing::new(b"synthetic-winner".to_vec())));
    let storage = Arc::new(credential_support::fake_storage::FakeStorage::default());
    let engine = Arc::new(Engine::new(
        Arc::new(credential_support::fake_adapter::FakeAdapter::default()),
        Arc::new(granted_approval::SharedApproval(Arc::clone(&shared))),
        Arc::<credential_support::fake_storage::FakeStorage>::clone(&storage),
    ));
    let gate = Arc::new(PublicationGate::default());
    *engine.publication_gate.lock().unwrap() = Some(Arc::clone(&gate));
    let running = Arc::clone(&engine);
    let second_request = request.clone();
    let first_cancel = Arc::clone(&cancel);
    let task = tokio::spawn(async move { running.acquire(request, 1, cancel).await });
    time::timeout(Duration::from_secs(2), gate.ready.notified()).await?;
    if revoke {
        controller.authorize_once(second_request.clone(), true)?;
        let replacement = controller.claim_permission(&second_request)?.unwrap();
        let second = replacement.begin(second_request, 2, Arc::new(AtomicBool::new(false)))?;
        controller.revoke()?;
        assert!(!first_cancel.load(Ordering::SeqCst));
        assert_eq!(
            second.outcome(),
            Some(ApprovalPreviewDisposition::Cancelled)
        );
    } else {
        shared.expire_original_deadline();
    }
    gate.release.notify_one();
    drop(task.await?.unwrap_err());
    assert!(storage.published.lock().unwrap().is_empty());
    assert_eq!(engine.status().await?.active_leases, 0);
    Ok(())
}
#[tokio::test]
async fn revoke_after_value_win_before_cache_insertion_cannot_publish() -> eyre::Result<()> {
    reject_late_publication(true).await
}
#[tokio::test]
async fn original_deadline_expiry_after_value_win_before_cache_insertion_cannot_publish()
-> eyre::Result<()> {
    reject_late_publication(false).await
}

struct FixtureApproval;
impl Approval for FixtureApproval {
    fn approve<'a>(
        &'a self,
        _request: &'a AcquireRequest,
        _pid: u32,
        _cancel: Arc<AtomicBool>,
        _work: WorkGuard,
    ) -> Pin<Box<dyn Future<Output = eyre::Result<bool>> + Send + 'a>> {
        Box::pin(async { Err(eyre::eyre!("normal approval forbidden")) })
    }
    fn fixture_decision<'a>(
        &'a self,
        request: &'a AcquireRequest,
        pid: u32,
        cancel: Arc<AtomicBool>,
        _work: WorkGuard,
        grant: Arc<CredentialGrant>,
    ) -> Pin<Box<dyn Future<Output = eyre::Result<ApprovalDecision>> + Send + 'a>> {
        Box::pin(async move {
            let shared = grant.begin(request.clone(), pid, cancel)?;
            assert!(shared.synthetic_fixture());
            assert!(!shared.supply(zeroize::Zeroizing::new(
                b"real-looking-arbitrary-input".to_vec()
            )));
            assert!(shared.request_provider());
            Ok(ApprovalDecision::Shared(shared))
        })
    }
}
#[tokio::test]
async fn typed_fixture_ipc_rejects_missing_expired_consumed_grants_and_ignores_live_cache()
-> eyre::Result<()> {
    let (_fixture, controller, _) = credential_fixture()?;
    let request = synthetic_credential_fixture::request();
    let adapter = Arc::new(credential_support::fake_adapter::FakeAdapter::default());
    let storage = Arc::new(credential_support::fake_storage::FakeStorage::default());
    let engine = Arc::new(Engine::new(
        Arc::<credential_support::fake_adapter::FakeAdapter>::clone(&adapter),
        Arc::new(FixtureApproval),
        Arc::<credential_support::fake_storage::FakeStorage>::clone(&storage),
    ));
    *engine.fixture_controller.lock().unwrap() = Some(Arc::clone(&controller));
    let cached = Lease::new(
        request.clone(),
        zeroize::Zeroizing::new(b"ordinary-live-cache-match".to_vec()),
        wire::unix_ms()?,
        Instant::now(),
        Duration::from_millis(LEASE_MILLIS),
    )?;
    let cache_id = cached.id.clone();
    engine.leases.lock().await.insert(cache_id.clone(), cached);
    let endpoint = format!(
        r"\\.\pipe\teamy-broker-test-fixture-{}",
        uuid::Uuid::new_v4()
    );
    let client = Client::new(None)?.with_endpoint(endpoint.clone());
    let serving = Arc::clone(&engine);
    let stop = teamy_cancellation::CancellationToken::new();
    let stopped = stop.clone();
    let task =
        tokio::spawn(async move { server::serve_at(serving, stopped, &endpoint, false).await });
    time::timeout(Duration::from_secs(2), async {
        while !client.status().await?.running {
            task::yield_now().await;
        }
        Ok::<_, eyre::Report>(())
    })
    .await??;
    drop(client.acquire_fixture(request.clone()).await.unwrap_err());
    controller.authorize_fixture(request.clone())?;
    controller
        .permission
        .lock()
        .unwrap()
        .as_mut()
        .unwrap()
        .expire_for_test();
    drop(client.acquire_fixture(request.clone()).await.unwrap_err());
    controller.authorize_fixture(request.clone())?;
    drop(controller.claim_fixture_permission(&request)?);
    drop(client.acquire_fixture(request.clone()).await.unwrap_err());
    assert_eq!(adapter.calls.load(Ordering::SeqCst), 0);
    assert!(storage.published.lock().unwrap().is_empty());
    controller.authorize_fixture(request.clone())?;
    let value = client.acquire_fixture(request.clone()).await?;
    assert!(value.expose(|bytes| bytes == PROVIDER)?);
    assert_ne!(value.lease_id, cache_id);
    assert_eq!(adapter.calls.load(Ordering::SeqCst), 0);
    assert_eq!(storage.published.lock().unwrap().len(), 1);
    drop(client.acquire_fixture(request.clone()).await.unwrap_err());
    drop(client.acquire(request).await.unwrap_err());
    assert_eq!(adapter.calls.load(Ordering::SeqCst), 0);
    client.purge(Some(value.lease_id)).await?;
    client.stop_force().await?;
    task.await??;
    Ok(())
}
#[test]
fn synthetic_vault_name_and_changed_fixture_metadata_cannot_select_fixture() -> eyre::Result<()> {
    let (_fixture, controller, live) = credential_fixture()?;
    assert!(live.secret_ref.starts_with("op://Synthetic/"));
    assert!(controller.authorize_fixture(live.clone()).is_err());
    controller.authorize_once(live.clone(), true)?;
    assert!(
        !controller
            .claim_permission(&live)?
            .unwrap()
            .synthetic_fixture
    );
    for field in 0..6 {
        let mut changed = synthetic_credential_fixture::request();
        match field {
            0 => changed.account.push('x'),
            1 => changed.secret_ref.push('x'),
            2 => changed.requesting_app.push('x'),
            3 => changed.purpose.push('x'),
            4 => changed.destination.push('x'),
            _ => {
                changed.backend =
                    Backend::WindowsCredentialManager("teamy-broker/fixture-spoof".into());
            }
        }
        assert!(controller.authorize_fixture(changed).is_err());
    }
    Ok(())
}
#[tokio::test]
async fn message_read_distinguishes_timeout_closed_and_rejected_frames() -> eyre::Result<()> {
    let (_fixture, controller, _) = credential_fixture()?;
    for expected in [
        PhoneFailureCategory::Deadline,
        PhoneFailureCategory::ReadClosed,
        PhoneFailureCategory::MessageRejected,
    ] {
        let (mut reader, mut writer) = io::duplex(64);
        controller.phase(PhonePhase::MessageRead);
        if expected == PhoneFailureCategory::ReadClosed {
            drop(writer);
        } else if expected == PhoneFailureCategory::MessageRejected {
            writer.write_u32(16385).await?;
            drop(writer);
        }
        drop(
            super::message_read::read(&mut reader, &controller, Duration::from_millis(20))
                .await
                .unwrap_err(),
        );
        assert_eq!(
            controller
                .status()?
                .diagnostic
                .last_failure
                .unwrap()
                .category,
            expected
        );
    }
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn idle_scheduling_slack_does_not_allow_slow_partial_frames() -> eyre::Result<()> {
    let (_fixture, controller, _) = credential_fixture()?;
    let (mut reader, mut writer) = io::duplex(1024);
    let owned = Arc::clone(&controller);
    let read = tokio::spawn(async move {
        owned.phase(PhonePhase::MessageRead);
        super::message_read::read(&mut reader, &owned, super::timing::IDLE).await
    });
    time::sleep(Duration::from_secs(7)).await;
    wire::write(
        &mut writer,
        &message::Message {
            version: 1,
            scope: SCOPE.into(),
            session_id: "idle-test".into(),
            sequence: 1,
            operation: "poll".into(),
            request_id: None,
            decision: None,
            duration_seconds: None,
            cosigner_spki_b64: None,
            cosignature_b64: None,
            includes_pfx: None,
        },
    )
    .await?;
    assert_eq!(read.await??.sequence, 1);
    let (mut reader, mut writer) = io::duplex(64);
    let owned = Arc::clone(&controller);
    let read = tokio::spawn(async move {
        super::message_read::read(&mut reader, &owned, super::timing::IDLE).await
    });
    writer.write_u8(0).await?;
    time::sleep(Duration::from_secs(4)).await;
    writer.write_u8(0).await?;
    time::sleep(Duration::from_secs(2)).await;
    drop(read.await?.unwrap_err());
    assert_eq!(
        controller
            .status()?
            .diagnostic
            .last_failure
            .unwrap()
            .category,
        PhoneFailureCategory::Deadline
    );
    Ok(())
}
async fn slow_tls(
    controller: Arc<Controller>,
    record: Record,
    cert: Vec<u8>,
    key: Vec<u8>,
) -> eyre::Result<(TlsStream<DuplexStream>, JoinHandle<eyre::Result<()>>)> {
    let config = client_config(&record, cert, key);
    let (client, server) = io::duplex(32768);
    let task = tokio::spawn(transport::test_slow_connection(server, controller, record));
    let connector = tokio_rustls::TlsConnector::from(Arc::new(config));
    let tls = time::timeout(
        super::timing::CLIENT_CONNECT,
        connector.connect(ServerName::IpAddress(Ipv4Addr::LOCALHOST.into()), client),
    )
    .await??;
    Ok((tls, task))
}
#[tokio::test(start_paused = true)]
async fn slow_authorized_tls_supply_and_graceful_reconnect_keep_deadlines_and_sessions()
-> eyre::Result<()> {
    let (_fixture, controller, _) = credential_fixture()?;
    let (cert, key) = phone();
    // Replace only the isolated fixture's test certificate, never the resident relationship.
    controller.revoke()?;
    controller.arm()?;
    let initial = controller.record()?.unwrap();
    controller.enroll(&initial.generation, &cert)?;
    *controller.pair_until.lock().unwrap() = None;
    let request = synthetic_credential_fixture::request();
    controller.authorize_fixture(request.clone())?;
    let cancel = Arc::new(AtomicBool::new(false));
    let shared =
        controller
            .claim_fixture_permission(&request)?
            .begin(request, 1, Arc::clone(&cancel))?;
    let (mut tls, task) = slow_tls(
        Arc::clone(&controller),
        controller.record()?.unwrap(),
        cert.clone(),
        key.clone(),
    )
    .await?;
    let hello: message::Reply =
        time::timeout(super::timing::CLIENT_CONNECT, wire::read(&mut tls)).await??;
    let id = hello.pending.unwrap().request_id;
    time::sleep(Duration::from_secs(7)).await;
    let supply = message::Message {
        version: 1,
        scope: SCOPE.into(),
        session_id: hello.session_id.clone(),
        sequence: 1,
        operation: "supply".into(),
        request_id: Some(id.clone()),
        decision: None,
        duration_seconds: None,
        cosigner_spki_b64: None,
        cosignature_b64: None,
        includes_pfx: None,
    };
    let reply: message::Reply = time::timeout(super::timing::CLIENT_EXCHANGE, async {
        wire::write(&mut tls, &supply).await?;
        wire::write_secret(&mut tls, INPUT).await?;
        wire::read(&mut tls).await
    })
    .await??;
    assert_eq!(reply.accepted, Some(true));
    assert!(reply.pending.is_none());
    assert_eq!(shared.take_supply().unwrap().as_slice(), INPUT);
    tls.shutdown().await?;
    drop(tls);
    drop(task.await?.unwrap_err());
    assert_eq!(
        controller
            .status()?
            .diagnostic
            .last_failure
            .unwrap()
            .category,
        PhoneFailureCategory::ReadClosed
    );
    let (mut tls, task) = slow_tls(
        Arc::clone(&controller),
        controller.record()?.unwrap(),
        cert,
        key,
    )
    .await?;
    let fresh: message::Reply =
        time::timeout(super::timing::CLIENT_CONNECT, wire::read(&mut tls)).await??;
    assert_ne!(fresh.session_id, hello.session_id);
    assert!(fresh.pending.is_none());
    wire::write(&mut tls, &supply).await?;
    let rejected: eyre::Result<message::Reply> = wire::read(&mut tls).await;
    drop(rejected.unwrap_err());
    drop(task.await?.unwrap_err());
    assert!(!cancel.load(Ordering::SeqCst));
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn slow_exchange_never_renews_request_deadline_or_accepts_cancelled_supply()
-> eyre::Result<()> {
    for expire in [false, true] {
        let (_fixture, controller, _) = credential_fixture()?;
        let (cert, key) = phone();
        controller.revoke()?;
        controller.arm()?;
        let initial = controller.record()?.unwrap();
        controller.enroll(&initial.generation, &cert)?;
        *controller.pair_until.lock().unwrap() = None;
        let request = synthetic_credential_fixture::request();
        controller.authorize_fixture(request.clone())?;
        let cancel = Arc::new(AtomicBool::new(false));
        let shared = controller.claim_fixture_permission(&request)?.begin(
            request,
            1,
            Arc::clone(&cancel),
        )?;
        let (mut tls, task) = slow_tls(
            Arc::clone(&controller),
            controller.record()?.unwrap(),
            cert,
            key,
        )
        .await?;
        let hello: message::Reply = wire::read(&mut tls).await?;
        let supply = message::Message {
            version: 1,
            scope: SCOPE.into(),
            session_id: hello.session_id,
            sequence: 1,
            operation: "supply".into(),
            request_id: Some(hello.pending.unwrap().request_id),
            decision: None,
            duration_seconds: None,
            cosigner_spki_b64: None,
            cosignature_b64: None,
            includes_pfx: None,
        };
        let (exchange, ()) = tokio::join!(
            async {
                time::timeout(super::timing::CLIENT_EXCHANGE, async {
                    wire::write(&mut tls, &supply).await?;
                    wire::write_secret(&mut tls, INPUT).await?;
                    wire::read::<message::Reply, _>(&mut tls).await
                })
                .await
            },
            async {
                time::sleep(Duration::from_secs(1)).await;
                if expire {
                    shared.expire_original_deadline();
                } else {
                    cancel.store(true, Ordering::SeqCst);
                }
            }
        );
        let reply = exchange??;
        assert_eq!(reply.accepted, Some(false));
        assert!(reply.pending.is_none());
        assert!(shared.take_supply().is_none());
        assert_eq!(
            shared.outcome(),
            Some(if expire {
                ApprovalPreviewDisposition::TimedOut
            } else {
                ApprovalPreviewDisposition::Cancelled
            })
        );
        tls.shutdown().await?;
        drop(tls);
        drop(task.await?.unwrap_err());
    }
    Ok(())
}

#[test]
fn stale_pairing_cleanup_cannot_cancel_new_attempt() {
    let f = Fixture::new();
    let c = f.controller();
    c.arm().unwrap();
    let old = Arc::clone(c.confirmation.lock().unwrap().as_ref().unwrap());
    c.revoke().unwrap();
    c.arm().unwrap();
    let fresh = Arc::clone(c.confirmation.lock().unwrap().as_ref().unwrap());
    c.finish_pairing_attempt(&old);
    assert!(c.pairing_live().unwrap());
    assert_eq!(
        c.status().unwrap().pairing_attempt_id,
        Some(fresh.id.clone())
    );
    assert!(!fresh.finished());
    c.revoke().unwrap();
    assert!(fresh.finished());
}

#[test]
fn acquisition_boundary_pins_generation_window_attempt() {
    let f = Fixture::new();
    let c = f.controller();
    c.arm().unwrap();
    let (identity, until, old) = c.capture_pairing().unwrap();
    assert!(until > Instant::now());
    c.revoke().unwrap();
    c.arm().unwrap();
    assert!(!c.pairing_is_current(&identity.generation, &old));
    let (new_identity, _, fresh) = c.capture_pairing().unwrap();
    assert_ne!(identity.generation, new_identity.generation);
    assert_ne!(old.id, fresh.id);
    c.finish_pairing_attempt(&old);
    assert!(c.pairing_is_current(&new_identity.generation, &fresh));
    c.revoke().unwrap();
}

fn isolated_pair_pipe() -> (String, NamedPipeServer) {
    let endpoint = format!(r"\\.\pipe\teamy-pairing-test-{}", uuid::Uuid::new_v4());
    let pipe = pipe_security::create(&endpoint, true).unwrap();
    (endpoint, pipe)
}
async fn pair_pipe_hello(pipe: &mut NamedPipeServer) {
    pipe.connect().await.unwrap();
    wire::write(
        pipe,
        &Hello {
            version: VERSION,
            instance_id: uuid::Uuid::new_v4().to_string(),
            capabilities: CAPABILITIES
                .iter()
                .map(|s| (*s).into())
                .chain(iter::once("persistent-no-vault-phone-v1".into()))
                .collect(),
        },
    )
    .await
    .unwrap();
    let _: Hello = wire::read(pipe).await.unwrap();
}
#[tokio::test]
async fn secured_pipe_dispatch_inspect_confirm_and_replay() {
    let f = Fixture::new();
    let c = f.controller();
    c.arm().unwrap();
    let (_, _, attempt) = c.capture_pairing().unwrap();
    attempt
        .publish(zeroize::Zeroizing::new("ABCD 1234 DCBA 5678".into()))
        .unwrap();
    for step in 0..3 {
        let (endpoint, mut pipe) = isolated_pair_pipe();
        let server = Arc::clone(&c);
        let task = tokio::spawn(async move {
            pair_pipe_hello(&mut pipe).await;
            let request: Request = wire::read(&mut pipe).await.unwrap();
            request.validate().unwrap();
            let peer = Hello {
                version: VERSION,
                instance_id: "test".into(),
                capabilities: vec!["persistent-no-vault-phone-v1".into()],
            };
            super::super::phone_control_session::execute_with(&mut pipe, &peer, &request, &server)
                .await
        });
        let client = Client::new(None)
            .unwrap()
            .with_endpoint(endpoint)
            .with_deadlines(Duration::from_secs(1), Duration::from_secs(1));
        if step == 0 {
            let result = client.pairing_inspect(&attempt.id).await.unwrap();
            assert_eq!(result.comparison, "ABCD 1234 DCBA 5678");
        } else {
            let code = PairingCode {
                comparison: "ABCD 1234 DCBA 5678".into(),
            };
            if step == 1 {
                assert!(
                    client
                        .pairing_confirm(&attempt.id, &code)
                        .await
                        .unwrap()
                        .accepted
                );
            } else {
                let _ = client
                    .pairing_confirm(&attempt.id, &code)
                    .await
                    .expect_err("replay must close/reject");
            }
        }
        let result = task.await.unwrap();
        if step == 2 {
            let _ = result.expect_err("replay dispatch rejected");
        } else {
            result.unwrap();
        }
    }
    assert!(attempt.accepted());
    c.revoke().unwrap();
}
#[tokio::test]
async fn pairing_sdk_total_deadline_bounds_stalled_partial_frames() {
    for operation in ["inspect", "confirm", "cancel"] {
        for partial in [false, true] {
            let (endpoint, mut pipe) = isolated_pair_pipe();
            let task = tokio::spawn(async move {
                pair_pipe_hello(&mut pipe).await;
                let _: Request = wire::read(&mut pipe).await.unwrap();
                if operation == "confirm" {
                    let _: PairingCode = wire::read(&mut pipe).await.unwrap();
                }
                if partial {
                    pipe.write_all(&[0, 0]).await.unwrap();
                }
                time::sleep(Duration::from_secs(1)).await;
            });
            let client = Client::new(None)
                .unwrap()
                .with_endpoint(endpoint)
                .with_deadlines(Duration::from_secs(1), Duration::from_millis(80));
            let id = uuid::Uuid::new_v4().to_string();
            let start = Instant::now();
            let code = PairingCode {
                comparison: "ABCD 1234 DCBA 5678".into(),
            };
            match operation {
                "inspect" => {
                    let _ = client.pairing_inspect(&id).await.expect_err("deadline");
                }
                "confirm" => {
                    let _ = client
                        .pairing_confirm(&id, &code)
                        .await
                        .expect_err("deadline");
                }
                _ => {
                    let _ = client.pairing_cancel(&id).await.expect_err("deadline");
                }
            }
            assert!(start.elapsed() < Duration::from_secs(1));
            task.abort();
        }
    }
}
#[tokio::test]
async fn pairing_sdk_cancellation_drops_partial_exchange_pipe() {
    let (endpoint, mut pipe) = isolated_pair_pipe();
    let (seen, wait) = oneshot::channel();
    let server = tokio::spawn(async move {
        pair_pipe_hello(&mut pipe).await;
        let _: Request = wire::read(&mut pipe).await.unwrap();
        let _ = seen.send(());
        let mut byte = [0];
        assert_eq!(
            time::timeout(Duration::from_secs(1), pipe.read(&mut byte))
                .await
                .unwrap()
                .unwrap(),
            0
        );
    });
    let client = Client::new(None).unwrap().with_endpoint(endpoint);
    let caller = tokio::spawn(async move {
        client
            .pairing_inspect(&uuid::Uuid::new_v4().to_string())
            .await
    });
    wait.await.unwrap();
    caller.abort();
    let _ = caller.await;
    server.await.unwrap();
}

#[test]
fn safe_pairing_diagnostics_have_stage_and_category_without_code() {
    let f = Fixture::new();
    let c = f.controller();
    c.arm().unwrap();
    let (_, _, a) = c.capture_pairing().unwrap();
    a.track(Arc::downgrade(&c));
    a.stage(PhonePhase::PairingComparison);
    a.failure(PhoneFailureCategory::ReadClosed);
    let s = c.status().unwrap();
    assert_eq!(s.diagnostic.phase, PhonePhase::PairingComparison);
    assert_eq!(
        s.diagnostic.last_failure.unwrap().category,
        PhoneFailureCategory::ReadClosed
    );
    assert!(!format!("{s:?}").contains("ABCD"));
    c.revoke().unwrap();
}

#[test]
fn pairing_transport_diagnostic_keeps_only_numeric_kind_and_elapsed() {
    let f = Fixture::new();
    let c = f.controller();
    c.phase(PhonePhase::PairingComparison);
    c.transport_failure(&IoError::from_raw_os_error(10054));
    let d = c.status().unwrap().diagnostic;
    let failure = d.last_failure.unwrap();
    assert_eq!(failure.transport_os_code, Some(10054));
    assert_eq!(
        failure.transport_kind,
        Some(PhoneTransportKind::ConnectionReset)
    );
    assert!(failure.elapsed_phase_ms.is_some());
    assert!(d.phase_started_unix_ms.is_some());
    let secret = "secret-session-code";
    c.transport_failure(&IoError::new(ErrorKind::ConnectionAborted, secret));
    assert!(!format!("{:?}", c.status().unwrap()).contains(secret));
}

#[test]
fn legacy_decide_payload_omitting_duration_defaults_to_once_15m_and_rejects_bad_values() {
    let request_id = uuid::Uuid::new_v4().to_string();
    let legacy = format!(
        r#"{{"version":1,"scope":"{SCOPE}","session_id":"session","sequence":1,"operation":"decide","request_id":"{request_id}","decision":"approve"}}"#
    );
    let parsed = Message::from_json(&legacy).unwrap();
    parsed.validate("session", 1).unwrap();
    assert_eq!(parsed.duration_seconds, None);
    assert_eq!(parsed.explicit_approval_duration().unwrap(), None);

    let explicit_null = format!(
        r#"{{"version":1,"scope":"{SCOPE}","session_id":"session","sequence":1,"operation":"decide","request_id":"{request_id}","decision":"approve","duration_seconds":null}}"#
    );
    let parsed_null = Message::from_json(&explicit_null).unwrap();
    parsed_null.validate("session", 1).unwrap();
    assert_eq!(parsed_null.duration_seconds, None);

    for duration in ApprovalDuration::ALL {
        let message = Message {
            version: 1,
            scope: SCOPE.into(),
            session_id: "session".into(),
            sequence: 1,
            operation: "decide".into(),
            request_id: Some(request_id.clone()),
            decision: Some("approve".into()),
            duration_seconds: Some(duration.consent_secs()),
            cosigner_spki_b64: None,
            cosignature_b64: None,
            includes_pfx: None,
        };
        message.validate("session", 1).unwrap();
        assert_eq!(
            message.explicit_approval_duration().unwrap(),
            Some(duration)
        );
    }

    for invalid_secs in [0_u64, 60, 899, 1_234, 604_801] {
        let invalid = Message {
            version: 1,
            scope: SCOPE.into(),
            session_id: "session".into(),
            sequence: 1,
            operation: "decide".into(),
            request_id: Some(request_id.clone()),
            decision: Some("approve".into()),
            duration_seconds: Some(invalid_secs),
            cosigner_spki_b64: None,
            cosignature_b64: None,
            includes_pfx: None,
        };
        drop(invalid.validate("session", 1).unwrap_err());
    }

    for (operation, id, decision) in [
        ("poll", None, None),
        ("supply", Some(request_id.clone()), None),
        ("decide", Some(request_id.clone()), Some("deny".into())),
        ("decide", Some(request_id.clone()), Some("cancel".into())),
    ] {
        let invalid = Message {
            version: 1,
            scope: SCOPE.into(),
            session_id: "session".into(),
            sequence: 1,
            operation: operation.into(),
            request_id: id,
            decision,
            duration_seconds: Some(3_600),
            cosigner_spki_b64: None,
            cosignature_b64: None,
            includes_pfx: None,
        };
        drop(invalid.validate("session", 1).unwrap_err());
    }

    for bad_json in [
        format!(
            r#"{{"version":1,"scope":"{SCOPE}","session_id":"session","sequence":1,"operation":"decide","request_id":"{request_id}","decision":"approve","duration_seconds":"3600"}}"#
        ),
        format!(
            r#"{{"version":1,"scope":"{SCOPE}","session_id":"session","sequence":1,"operation":"decide","request_id":"{request_id}","decision":"approve","duration_seconds":-1}}"#
        ),
        format!(
            r#"{{"version":1,"scope":"{SCOPE}","session_id":"session","sequence":1,"operation":"decide","request_id":"{request_id}","decision":"approve","duration_seconds":3600.5}}"#
        ),
        format!(
            r#"{{"version":1,"scope":"{SCOPE}","session_id":"session","sequence":1,"operation":"decide","request_id":"{request_id}","decision":"approve","duration_seconds":true}}"#
        ),
    ] {
        drop(Message::from_json(&bad_json).unwrap_err());
    }
}

async fn send_decide_with_duration(
    tls: &mut TlsStream<TcpStream>,
    session: &str,
    sequence: u64,
    id: &str,
    decision: &str,
    duration_seconds: Option<u64>,
) -> eyre::Result<message::Reply> {
    let message = message::Message {
        version: 1,
        scope: SCOPE.into(),
        session_id: session.into(),
        sequence,
        operation: "decide".into(),
        request_id: Some(id.to_owned()),
        decision: Some(decision.to_owned()),
        duration_seconds,
        cosigner_spki_b64: None,
        cosignature_b64: None,
        includes_pfx: None,
    };
    wire::write(tls, &message).await?;
    tls.flush().await?;
    wire::read(tls).await
}

#[tokio::test]
async fn phone_approval_duration_persists_remembered_grant_and_enforces_cap_over_tls()
-> eyre::Result<()> {
    let fixture = Fixture::new();
    let dir = fixture.0.parent().unwrap();
    let prefs = UserPreferences {
        max_grant_duration: MaxGrantDurationSeconds::try_from(14_400).unwrap(),
        ..UserPreferences::default()
    };
    let home = AppHome(dir.to_path_buf());
    prefs.save(&home)?;

    let controller = fixture.controller();
    controller.arm()?;
    let initial = controller.record()?.unwrap();
    let (cert, key) = phone();
    controller.enroll(&initial.generation, &cert)?;
    *controller.pair_until.lock().unwrap() = None;

    let request = AcquireRequest {
        account: "Synthetic".into(),
        secret_ref: "op://Synthetic/Phone/token".into(),
        requesting_app: "synthetic-phone-app".into(),
        purpose: "synthetic remembered phone approval".into(),
        destination: "https://phone.example.invalid/dummy".into(),
        backend: Backend::Memory,
    };
    controller.authorize_once(request.clone(), false)?;
    let granted = controller.claim_permission(&request)?.unwrap();
    let cancel = Arc::new(AtomicBool::new(false));
    let shared = granted.begin(request.clone(), 42, Arc::clone(&cancel))?;

    let store_path = dir.join("grants-v1.dpapi");
    let storage = Arc::new(credential_support::fake_storage::FakeStorage::default());
    let adapter = Arc::new(credential_support::fake_adapter::FakeAdapter::default());
    let engine = Arc::new(
        Engine::new(
            Arc::<credential_support::fake_adapter::FakeAdapter>::clone(&adapter),
            Arc::new(granted_approval::SharedApproval(Arc::clone(&shared))),
            storage,
        )
        .with_grant_store(Arc::new(GrantStore::at_path(store_path.clone())?)),
    );

    let (mut tls, task) = connect(
        Arc::clone(&controller),
        controller.record()?.unwrap(),
        cert,
        key,
    )
    .await?;
    let hello: message::Reply = wire::read(&mut tls).await?;
    let pending = hello.pending.unwrap();
    assert_eq!(
        pending.credential.unwrap().max_grant_duration_seconds,
        Some(14_400)
    );

    // Exceeding configured 4h cap must fail closed without resolving or requesting upstream read.
    let rejected = send_decide_with_duration(
        &mut tls,
        &hello.session_id,
        1,
        &pending.request_id,
        "approve",
        Some(86_400),
    )
    .await?;
    assert_eq!(rejected.accepted, Some(false));
    assert!(!shared.provider_requested.load(Ordering::Acquire));

    // Selecting 4h (within cap) starts desktop read and persists remembered consent.
    let acquire_engine = Arc::clone(&engine);
    let acquire_request = request.clone();
    let acquire_task =
        tokio::spawn(async move { acquire_engine.acquire(acquire_request, 42, cancel).await });
    let accepted = send_decide_with_duration(
        &mut tls,
        &hello.session_id,
        2,
        &pending.request_id,
        "approve",
        Some(14_400),
    )
    .await?;
    assert_eq!(accepted.accepted, Some(true));

    let grant = acquire_task.await??;
    let now = wire::unix_ms()?;
    assert!(grant.expires > now + LEASE_MILLIS);
    assert!(grant.expires <= now + 14_400 * 1_000 + 1_000);
    assert_eq!(adapter.calls.load(Ordering::SeqCst), 1);

    let status = engine.status().await?;
    assert_eq!(status.active_leases, 1);
    assert_eq!(status.active_remembered_grants, 1);

    let listed = engine.list_remembered_grants().await?;
    assert_eq!(listed.grants.len(), 1);
    let detail = engine
        .show_remembered_grant(listed.grants[0].id.clone())
        .await?
        .unwrap();
    assert_eq!(detail.backend, Backend::Memory);
    assert_eq!(detail.lease_duration_millis, 14_400 * 1_000);
    assert_eq!(detail.account, request.account);

    // Reloading GrantStore confirms DPAPI persistence matches desktop approvals identically.
    let reloaded = GrantStore::at_path(store_path)?;
    assert_eq!(reloaded.active_count(wire::unix_ms()?)?, 1);

    drop(tls);
    drop(task.await?.unwrap_err());
    Ok(())
}

#[tokio::test]
async fn phone_rejects_duration_on_preview_and_synthetic_fixture() -> eyre::Result<()> {
    let fixture = Fixture::new();
    let controller = fixture.controller();
    controller.arm()?;
    let initial = controller.record()?.unwrap();
    let (cert, key) = phone();
    controller.enroll(&initial.generation, &cert)?;
    *controller.pair_until.lock().unwrap() = None;

    // 1. No-vault preview rejects any explicit duration_seconds.
    let preview = fixture.1.begin(Arc::new(AtomicBool::new(false)))?;
    let (mut tls, task) = connect(
        Arc::clone(&controller),
        controller.record()?.unwrap(),
        cert.clone(),
        key.clone(),
    )
    .await?;
    let hello: message::Reply = wire::read(&mut tls).await?;
    let preview_id = hello.pending.unwrap().request_id;
    let rejected_preview = send_decide_with_duration(
        &mut tls,
        &hello.session_id,
        1,
        &preview_id,
        "approve",
        Some(900),
    )
    .await?;
    assert_eq!(rejected_preview.accepted, Some(false));
    assert!(preview.outcome().is_none());
    fixture
        .1
        .decide(&preview_id, ApprovalPreviewDisposition::DeniedTest)?;
    drop(tls);
    drop(task.await?.unwrap_err());

    // 2. Synthetic fixture omits max_grant_duration_seconds and rejects explicit durations.
    let fixture_req = synthetic_credential_fixture::request();
    controller.authorize_fixture(fixture_req.clone())?;
    let fixture_grant = controller.claim_fixture_permission(&fixture_req)?;
    let fixture_shared = fixture_grant.begin(fixture_req, 1, Arc::new(AtomicBool::new(false)))?;
    let (mut tls, task) = connect(
        Arc::clone(&controller),
        controller.record()?.unwrap(),
        cert,
        key,
    )
    .await?;
    let hello: message::Reply = wire::read(&mut tls).await?;
    let pending_fixture = hello.pending.unwrap();
    assert_eq!(
        pending_fixture
            .credential
            .as_ref()
            .unwrap()
            .max_grant_duration_seconds,
        None
    );
    assert!(!facet_json::to_string(&pending_fixture)?.contains("max_grant_duration_seconds"));
    let rejected_fixture = send_decide_with_duration(
        &mut tls,
        &hello.session_id,
        1,
        &pending_fixture.request_id,
        "approve",
        Some(3_600),
    )
    .await?;
    assert_eq!(rejected_fixture.accepted, Some(false));
    assert!(!fixture_shared.provider_requested.load(Ordering::Acquire));
    fixture_shared.resolve(ApprovalPreviewDisposition::DeniedTest);
    drop(tls);
    drop(task.await?.unwrap_err());
    Ok(())
}

#[tokio::test]
async fn manual_supply_overrides_phone_selected_duration_and_never_remembers() -> eyre::Result<()> {
    let fixture = Fixture::new();
    let dir = fixture.0.parent().unwrap();
    let controller = fixture.controller();
    controller.arm()?;
    let initial = controller.record()?.unwrap();
    let (cert, key) = phone();
    controller.enroll(&initial.generation, &cert)?;
    *controller.pair_until.lock().unwrap() = None;

    // Phone approves 4h, then manually supplies bytes before provider finishes -> 15m lease, 0 remembered grants.
    let request = AcquireRequest {
        account: "Synthetic".into(),
        secret_ref: "op://Synthetic/SupplyOverride/token".into(),
        requesting_app: "synthetic-supply-app".into(),
        purpose: "synthetic manual supply override".into(),
        destination: "https://supply.example.invalid/dummy".into(),
        backend: Backend::Memory,
    };
    controller.authorize_once(request.clone(), true)?;
    let supply_grant = controller.claim_permission(&request)?.unwrap();
    let cancel = Arc::new(AtomicBool::new(false));
    let shared = supply_grant.begin(request.clone(), 7, Arc::clone(&cancel))?;
    let slow_adapter = Arc::new(credential_support::fake_adapter::FakeAdapter::default());
    let engine = Arc::new(
        Engine::new(
            slow_adapter,
            Arc::new(granted_approval::SharedApproval(Arc::clone(&shared))),
            Arc::new(credential_support::fake_storage::FakeStorage::default()),
        )
        .with_grant_store(Arc::new(GrantStore::at_path(
            dir.join("supply-grants.dpapi"),
        )?)),
    );
    let (mut tls, task) = connect(
        Arc::clone(&controller),
        controller.record()?.unwrap(),
        cert,
        key,
    )
    .await?;
    let hello: message::Reply = wire::read(&mut tls).await?;
    let supply_id = hello.pending.unwrap().request_id;
    let accepted = send_decide_with_duration(
        &mut tls,
        &hello.session_id,
        1,
        &supply_id,
        "approve",
        Some(14_400),
    )
    .await?;
    assert_eq!(accepted.accepted, Some(true));
    assert_eq!(shared.selected_duration(), ApprovalDuration::FourHours);
    let supply_msg = message::Message {
        version: 1,
        scope: SCOPE.into(),
        session_id: hello.session_id.clone(),
        sequence: 2,
        operation: "supply".into(),
        request_id: Some(supply_id),
        decision: None,
        duration_seconds: None,
        cosigner_spki_b64: None,
        cosignature_b64: None,
        includes_pfx: None,
    };
    wire::write(&mut tls, &supply_msg).await?;
    wire::write_secret(&mut tls, b"synthetic-manual-value").await?;
    let supply_reply: message::Reply = wire::read(&mut tls).await?;
    assert_eq!(supply_reply.accepted, Some(true));
    assert_eq!(shared.selected_duration(), ApprovalDuration::Once15m);

    let lease = engine.acquire(request, 7, cancel).await?;
    let now = wire::unix_ms()?;
    assert!(lease.expires <= now + LEASE_MILLIS + 1_000);
    assert_eq!(engine.status().await?.active_remembered_grants, 0);

    drop(tls);
    drop(task.await?.unwrap_err());
    Ok(())
}

#[test]
fn cosign_message_validation_rejects_unexpected_fields_and_invalid_shapes() {
    let request_id = uuid::Uuid::new_v4().to_string();

    let register_json = format!(
        r#"{{"version":1,"scope":"{SCOPE}","session_id":"session","sequence":1,"operation":"register-cosigner","request_id":null,"decision":null,"cosigner_spki_b64":"AQID"}}"#
    );
    let parsed_reg = Message::from_json(&register_json).unwrap();
    parsed_reg.validate("session", 1).unwrap();

    let cosign_approve_json = format!(
        r#"{{"version":1,"scope":"{SCOPE}","session_id":"session","sequence":2,"operation":"cosign","request_id":"{request_id}","decision":"approve","cosignature_b64":"BAUG"}}"#
    );
    let parsed_approve = Message::from_json(&cosign_approve_json).unwrap();
    parsed_approve.validate("session", 2).unwrap();

    let cosign_deny_json = format!(
        r#"{{"version":1,"scope":"{SCOPE}","session_id":"session","sequence":3,"operation":"cosign","request_id":"{request_id}","decision":"deny"}}"#
    );
    let parsed_deny = Message::from_json(&cosign_deny_json).unwrap();
    parsed_deny.validate("session", 3).unwrap();

    for invalid_json in [
        // register-cosigner missing SPKI or carrying request_id/decision/cosignature
        format!(
            r#"{{"version":1,"scope":"{SCOPE}","session_id":"session","sequence":1,"operation":"register-cosigner","request_id":null,"decision":null}}"#
        ),
        format!(
            r#"{{"version":1,"scope":"{SCOPE}","session_id":"session","sequence":1,"operation":"register-cosigner","request_id":"{request_id}","decision":null,"cosigner_spki_b64":"AQID"}}"#
        ),
        format!(
            r#"{{"version":1,"scope":"{SCOPE}","session_id":"session","sequence":1,"operation":"register-cosigner","request_id":null,"decision":"approve","cosigner_spki_b64":"AQID"}}"#
        ),
        format!(
            r#"{{"version":1,"scope":"{SCOPE}","session_id":"session","sequence":1,"operation":"register-cosigner","request_id":null,"decision":null,"cosigner_spki_b64":"AQID","cosignature_b64":"BAUG"}}"#
        ),
        // cosign approve without signature, or deny/cancel with signature, or duration_seconds
        format!(
            r#"{{"version":1,"scope":"{SCOPE}","session_id":"session","sequence":1,"operation":"cosign","request_id":"{request_id}","decision":"approve"}}"#
        ),
        format!(
            r#"{{"version":1,"scope":"{SCOPE}","session_id":"session","sequence":1,"operation":"cosign","request_id":"{request_id}","decision":"deny","cosignature_b64":"BAUG"}}"#
        ),
        format!(
            r#"{{"version":1,"scope":"{SCOPE}","session_id":"session","sequence":1,"operation":"cosign","request_id":"{request_id}","decision":"cancel","cosignature_b64":"BAUG"}}"#
        ),
        format!(
            r#"{{"version":1,"scope":"{SCOPE}","session_id":"session","sequence":1,"operation":"cosign","request_id":"{request_id}","decision":"approve","cosignature_b64":"BAUG","duration_seconds":900}}"#
        ),
        // unexpected cosign fields on poll / decide
        format!(
            r#"{{"version":1,"scope":"{SCOPE}","session_id":"session","sequence":1,"operation":"poll","request_id":null,"decision":null,"cosigner_spki_b64":"AQID"}}"#
        ),
        format!(
            r#"{{"version":1,"scope":"{SCOPE}","session_id":"session","sequence":1,"operation":"decide","request_id":"{request_id}","decision":"approve","cosignature_b64":"BAUG"}}"#
        ),
    ] {
        if let Ok(msg) = Message::from_json(&invalid_json) {
            drop(msg.validate("session", 1).unwrap_err());
        }
    }

    // Unknown field rejected by MessageReadModel.
    let unknown_field = format!(
        r#"{{"version":1,"scope":"{SCOPE}","session_id":"session","sequence":1,"operation":"poll","request_id":null,"decision":null,"extra":true}}"#
    );
    drop(Message::from_json(&unknown_field).unwrap_err());
}

async fn send_register_cosigner(
    tls: &mut TlsStream<TcpStream>,
    session: &str,
    sequence: u64,
    spki_b64: &str,
) -> eyre::Result<message::Reply> {
    let msg = message::Message {
        version: 1,
        scope: SCOPE.into(),
        session_id: session.into(),
        sequence,
        operation: "register-cosigner".into(),
        request_id: None,
        decision: None,
        duration_seconds: None,
        cosigner_spki_b64: Some(spki_b64.to_owned()),
        cosignature_b64: None,
        includes_pfx: None,
    };
    wire::write(tls, &msg).await?;
    tls.flush().await?;
    wire::read(tls).await
}

async fn send_cosign(
    tls: &mut TlsStream<TcpStream>,
    session: &str,
    sequence: u64,
    id: &str,
    decision: &str,
    cosignature_b64: Option<&str>,
) -> eyre::Result<message::Reply> {
    let msg = message::Message {
        version: 1,
        scope: SCOPE.into(),
        session_id: session.into(),
        sequence,
        operation: "cosign".into(),
        request_id: Some(id.to_owned()),
        decision: Some(decision.to_owned()),
        duration_seconds: None,
        cosigner_spki_b64: None,
        cosignature_b64: cosignature_b64.map(str::to_owned),
        includes_pfx: None,
    };
    wire::write(tls, &msg).await?;
    tls.flush().await?;
    wire::read(tls).await
}

#[tokio::test]
async fn phone_cosigner_registration_persists_blocks_silent_replacement_and_clears_on_revoke()
-> eyre::Result<()> {
    let fixture = Fixture::new();
    let controller = fixture.controller();
    assert!(!controller.cosigner_info()?.paired);
    assert!(!controller.cosigner_info()?.registered);

    controller.arm()?;
    let initial = controller.record()?.unwrap();
    let (cert, key) = phone();
    controller.enroll(&initial.generation, &cert)?;
    *controller.pair_until.lock().unwrap() = None;

    let info_before = controller.cosigner_info()?;
    assert!(info_before.paired);
    assert!(!info_before.registered);
    assert!(info_before.spki_b64.is_none());

    let primary = EphemeralP256Cosigner::generate()?;
    let replacement = EphemeralP256Cosigner::generate()?;

    let (mut tls, task) = connect(
        Arc::clone(&controller),
        controller.record()?.unwrap(),
        cert.clone(),
        key.clone(),
    )
    .await?;
    let hello: message::Reply = wire::read(&mut tls).await?;

    // Invalid SPKI is rejected without persisting.
    let bad_reply =
        send_register_cosigner(&mut tls, &hello.session_id, 1, "not-valid-spki").await?;
    assert_eq!(bad_reply.accepted, Some(false));
    assert!(!controller.cosigner_info()?.registered);

    // Valid P-256 SPKI registers cleanly.
    let first_reply =
        send_register_cosigner(&mut tls, &hello.session_id, 2, &primary.spki_b64).await?;
    assert_eq!(first_reply.accepted, Some(true));
    let info_after = controller.cosigner_info()?;
    assert!(info_after.paired);
    assert!(info_after.registered);
    assert_eq!(
        info_after.spki_b64.as_deref(),
        Some(primary.spki_b64.as_str())
    );
    assert_eq!(
        info_after.spki_sha256.as_deref(),
        Some(primary.spki_sha256.as_str())
    );

    // Idempotent re-registration succeeds.
    let repeat_reply =
        send_register_cosigner(&mut tls, &hello.session_id, 3, &primary.spki_b64).await?;
    assert_eq!(repeat_reply.accepted, Some(true));

    // Silent replacement with a different SPKI is rejected.
    let replace_reply =
        send_register_cosigner(&mut tls, &hello.session_id, 4, &replacement.spki_b64).await?;
    assert_eq!(replace_reply.accepted, Some(false));
    assert_eq!(
        controller.cosigner_info()?.spki_b64.as_deref(),
        Some(primary.spki_b64.as_str())
    );

    drop(tls);
    drop(task.await?.unwrap_err());

    // Persisted SPKI survives controller reload from DPAPI store.
    let reloaded = fixture.controller();
    let reloaded_info = reloaded.cosigner_info()?;
    assert!(reloaded_info.paired && reloaded_info.registered);
    assert_eq!(
        reloaded_info.spki_b64.as_deref(),
        Some(primary.spki_b64.as_str())
    );

    // Revocation clears stored SPKI and persists cleared state.
    reloaded.revoke()?;
    let revoked_info = fixture.controller().cosigner_info()?;
    assert!(!revoked_info.paired);
    assert!(!revoked_info.registered);
    assert!(revoked_info.spki_b64.is_none());
    assert!(revoked_info.spki_sha256.is_none());
    drop((cert, key));
    Ok(())
}

struct CosignTestHarness {
    _fixture: Fixture,
    controller: Arc<Controller>,
    client: Client,
    tls: TlsStream<TcpStream>,
    tls_task: JoinHandle<eyre::Result<()>>,
    server_task: JoinHandle<eyre::Result<()>>,
    session_id: String,
    seq: u64,
    cosigner: EphemeralP256Cosigner,
}

impl CosignTestHarness {
    async fn start(register: bool) -> eyre::Result<Self> {
        let fixture = Fixture::new();
        let controller = fixture.controller();
        controller.arm()?;
        let initial = controller.record()?.unwrap();
        let (cert, key) = phone();
        controller.enroll(&initial.generation, &cert)?;
        *controller.pair_until.lock().unwrap() = None;

        let engine = Arc::new(Engine::new(
            Arc::new(credential_support::fake_adapter::FakeAdapter::default()),
            Arc::new(FixtureApproval),
            Arc::new(credential_support::fake_storage::FakeStorage::default()),
        ));
        *engine.fixture_controller.lock().unwrap() = Some(Arc::clone(&controller));

        let endpoint = format!(
            r"\\.\pipe\teamy-broker-cosign-test-{}",
            uuid::Uuid::new_v4()
        );
        let client = Client::new(None)?
            .with_endpoint(endpoint.clone())
            .with_deadlines(Duration::from_secs(2), Duration::from_secs(10));
        let serving = Arc::clone(&engine);
        let stop = teamy_cancellation::CancellationToken::new();
        let server_task =
            tokio::spawn(async move { server::serve_at(serving, stop, &endpoint, false).await });
        time::timeout(Duration::from_secs(2), async {
            while !client.status().await?.running {
                task::yield_now().await;
            }
            Ok::<_, eyre::Report>(())
        })
        .await??;

        let cosigner = EphemeralP256Cosigner::generate()?;
        let (mut tls, tls_task) = connect(
            Arc::clone(&controller),
            controller.record()?.unwrap(),
            cert,
            key,
        )
        .await?;
        let hello: message::Reply = wire::read(&mut tls).await?;
        let mut seq = 1_u64;
        if register {
            let reg = send_register_cosigner(&mut tls, &hello.session_id, seq, &cosigner.spki_b64)
                .await?;
            seq += 1;
            assert_eq!(reg.accepted, Some(true));
        }

        Ok(Self {
            _fixture: fixture,
            controller,
            client,
            tls,
            tls_task,
            server_task,
            session_id: hello.session_id,
            seq,
            cosigner,
        })
    }

    async fn poll_pending(&mut self) -> eyre::Result<SharedPreviewSnapshot> {
        time::timeout(Duration::from_secs(2), async {
            loop {
                let reply = send(&mut self.tls, &self.session_id, self.seq, None, None).await?;
                self.seq += 1;
                if let Some(pending) = reply.pending {
                    return Ok::<_, eyre::Report>(pending);
                }
                time::sleep(Duration::from_millis(15)).await;
            }
        })
        .await?
    }

    async fn poll_cleared(&mut self) -> eyre::Result<()> {
        time::timeout(Duration::from_secs(2), async {
            loop {
                let reply = send(&mut self.tls, &self.session_id, self.seq, None, None).await?;
                self.seq += 1;
                if reply.pending.is_none() {
                    return Ok::<_, eyre::Report>(());
                }
                time::sleep(Duration::from_millis(15)).await;
            }
        })
        .await?
    }

    async fn cosign(
        &mut self,
        id: &str,
        decision: &str,
        sig: Option<&str>,
    ) -> eyre::Result<message::Reply> {
        let reply =
            send_cosign(&mut self.tls, &self.session_id, self.seq, id, decision, sig).await?;
        self.seq += 1;
        Ok(reply)
    }

    async fn shutdown(self) -> eyre::Result<()> {
        drop(self.tls);
        drop(self.tls_task.await?.unwrap_err());
        self.client.stop_force().await?;
        self.server_task.await??;
        Ok(())
    }
}

fn sample_update_manifest() -> SignedUpdateManifest {
    SignedUpdateManifest {
        schema_version: SignedUpdateManifest::SCHEMA_VERSION,
        target_service: "teamy-mft-daemon".into(),
        app_version: "0.7.1".into(),
        git_revision: "d0495be".into(),
        build_unix_ms: 1_770_000_000_000,
        update_sequence: 42,
        exe_sha256: "A".repeat(64),
    }
}

#[tokio::test]
async fn phone_cosign_manifest_ipc_verifies_der_and_rejects_forged_wrong_key_tampered()
-> eyre::Result<()> {
    use crate::broker::signing::p256_cosignature::verify_p256_cosignature;
    use crate::protocol::FailureKind;
    use sha2::Digest;
    use sha2::Sha256;

    let mut harness = CosignTestHarness::start(false).await?;
    let manifest = sample_update_manifest();

    // Before registration: export reports paired=true, registered=false; cosign fails closed.
    let pre_export = harness.client.phone_cosigner_export().await?;
    assert!(pre_export.paired && !pre_export.registered);
    let pre_err = harness
        .client
        .phone_cosign_manifest(manifest.clone())
        .await
        .unwrap_err();
    assert_eq!(
        pre_err.downcast_ref::<FailureKind>(),
        Some(&FailureKind::ApprovalUnavailable)
    );

    // Register co-signer key over TLS 1.3 and verify export matches.
    let spki_b64 = harness.cosigner.spki_b64.clone();
    let reg = send_register_cosigner(
        &mut harness.tls,
        &harness.session_id,
        harness.seq,
        &spki_b64,
    )
    .await?;
    harness.seq += 1;
    assert_eq!(reg.accepted, Some(true));
    let exported = harness.client.phone_cosigner_export().await?;
    assert!(exported.paired && exported.registered);
    assert_eq!(exported.spki_b64.as_deref(), Some(spki_b64.as_str()));
    assert_eq!(
        exported.spki_sha256.as_deref(),
        Some(harness.cosigner.spki_sha256.as_str())
    );

    let ipc_call = {
        let client = harness.client.clone();
        let manifest = manifest.clone();
        tokio::spawn(async move { client.phone_cosign_manifest(manifest).await })
    };
    let pending = harness.poll_pending().await?;
    assert_eq!(pending.kind, "update-cosign-v1");
    assert!(pending.credential.is_none());
    assert_eq!(pending.update_manifest.as_deref(), Some(&manifest));
    let pending_json = facet_json::to_string(&pending)?;
    assert!(!pending_json.contains("\"credential\""));
    assert!(pending_json.contains("\"update_manifest\""));

    // Forged, wrong-key, and tampered signatures are all rejected without resolving.
    let payload = manifest.canonical_signing_payload()?;
    let rogue_sig = EphemeralP256Cosigner::generate()?.sign_der_b64(&payload)?;
    let tampered_sig = harness.cosigner.sign_der_b64(b"tampered-manifest-bytes")?;
    for bad_sig in ["AAAA", rogue_sig.as_str(), tampered_sig.as_str()] {
        let rejected = harness
            .cosign(&pending.request_id, "approve", Some(bad_sig))
            .await?;
        assert_eq!(rejected.accepted, Some(false));
        assert!(rejected.pending.is_some());
    }

    // Valid ASN.1 DER P-256 signature resolves cleanly.
    let valid_sig = harness.cosigner.sign_der_b64(&payload)?;
    let approved = harness
        .cosign(&pending.request_id, "approve", Some(&valid_sig))
        .await?;
    assert_eq!(approved.accepted, Some(true));
    assert!(approved.pending.is_none());

    let cosign_result = ipc_call.await??;
    assert_eq!(cosign_result.cosignature_b64, valid_sig);
    assert_eq!(cosign_result.cosigner_spki_b64, harness.cosigner.spki_b64);
    assert_eq!(
        cosign_result.cosigner_spki_sha256,
        harness.cosigner.spki_sha256
    );
    assert_eq!(
        cosign_result.manifest_sha256,
        format!("{:x}", Sha256::digest(&payload))
    );
    verify_p256_cosignature(
        &cosign_result.cosigner_spki_b64,
        &payload,
        &cosign_result.cosignature_b64,
    )?;

    harness.shutdown().await
}

#[tokio::test]
async fn phone_cosign_manifest_ipc_handles_deny_cancel_timeout_eof_and_revoke() -> eyre::Result<()>
{
    use crate::protocol::FailureKind;

    let mut harness = CosignTestHarness::start(true).await?;
    let manifest = sample_update_manifest();

    // 1. Deny -> UserDenied; Cancel -> RequestCancelled.
    for (decision, expected_kind) in [
        ("deny", FailureKind::UserDenied),
        ("cancel", FailureKind::RequestCancelled),
    ] {
        let call = {
            let client = harness.client.clone();
            let manifest = manifest.clone();
            tokio::spawn(async move { client.phone_cosign_manifest(manifest).await })
        };
        let pending = harness.poll_pending().await?;
        let reply = harness.cosign(&pending.request_id, decision, None).await?;
        assert_eq!(reply.accepted, Some(true));
        assert_eq!(
            call.await?.unwrap_err().downcast_ref::<FailureKind>(),
            Some(&expected_kind)
        );
    }

    // 2. Deadline expiry -> ApprovalTimedOut.
    let timeout_call = {
        let client = harness.client.clone();
        let manifest = manifest.clone();
        tokio::spawn(async move { client.phone_cosign_manifest(manifest).await })
    };
    let timeout_pending = harness.poll_pending().await?;
    harness
        .controller
        .cosign_hub
        .active(&timeout_pending.request_id)
        .unwrap()
        .expire_for_test();
    assert_eq!(
        timeout_call
            .await?
            .unwrap_err()
            .downcast_ref::<FailureKind>(),
        Some(&FailureKind::ApprovalTimedOut)
    );

    // 3. Client EOF cancels pending request immediately.
    let eof_call = {
        let client = harness.client.clone();
        let manifest = manifest.clone();
        tokio::spawn(async move { client.phone_cosign_manifest(manifest).await })
    };
    let _eof_pending = harness.poll_pending().await?;
    eof_call.abort();
    let _ = eof_call.await;
    harness.poll_cleared().await?;

    // 4. Revoking phone cancels in-flight co-sign and clears SPKI.
    let revoke_call = {
        let client = harness.client.clone();
        let manifest = manifest.clone();
        tokio::spawn(async move { client.phone_cosign_manifest(manifest).await })
    };
    let _revoke_pending = harness.poll_pending().await?;
    harness.controller.revoke()?;
    assert_eq!(
        revoke_call
            .await?
            .unwrap_err()
            .downcast_ref::<FailureKind>(),
        Some(&FailureKind::RequestCancelled)
    );
    let post_revoke = harness.client.phone_cosigner_export().await?;
    assert!(!post_revoke.paired && !post_revoke.registered);

    harness.shutdown().await
}

#[tokio::test]
async fn fullscreen_suppression_bails_when_phone_disconnected_and_approves_via_connected_phone()
-> eyre::Result<()> {
    use crate::broker::credential_approvals;
    use crate::broker::work_kind::WorkKind;
    use crate::broker::work_state::WorkState;
    use crate::platform::caller_process_tree::CallerProcessTree;
    use crate::platform::fullscreen_guard::FullscreenGameState;
    use crate::protocol::FailureKind;
    use std::time::Duration;

    let fixture = Fixture::new();
    let controller = fixture.controller();
    controller.arm()?;
    let initial = controller.record()?.unwrap();
    let (cert, _key) = phone();
    controller.enroll(&initial.generation, &cert)?;
    *controller.pair_until.lock().unwrap() = None;

    let request = AcquireRequest {
        account: "Synthetic".into(),
        secret_ref: "op://Synthetic/Dummy/token".into(),
        requesting_app: "synthetic-app".into(),
        purpose: "verify fullscreen suppression with phone".into(),
        destination: "https://api.example.invalid/v1".into(),
        backend: Backend::Memory,
    };

    // 1. Disconnected phone + active fullscreen game -> bails immediately with ApprovalUnavailable.
    assert!(!controller.is_connected());
    controller.authorize_once(request.clone(), true)?;
    let disconnected_grant = controller.claim_permission(&request)?.unwrap();
    let work_state = Arc::new(WorkState::default());
    let started = Instant::now();
    let err = credential_approvals::approve_with_fullscreen_state(
        request.clone(),
        4242,
        CallerProcessTree::empty(),
        Arc::new(AtomicBool::new(false)),
        work_state.phase(WorkKind::Approval),
        &disconnected_grant,
        UserPreferences::default(),
        FullscreenGameState::BorderlessFullscreen,
    )
    .unwrap_err();
    assert_eq!(
        err.downcast_ref::<FailureKind>(),
        Some(&FailureKind::ApprovalUnavailable)
    );
    assert!(started.elapsed() < Duration::from_secs(2));
    assert!(controller.credential_hub().snapshot().is_none());
    assert_eq!(work_state.snapshot().counts, [0; 6]);

    // 2. Connected phone + active fullscreen game -> skips desktop dialog and resolves via phone.
    controller.connected.store(true, Ordering::Release);
    assert!(controller.is_connected());
    controller.authorize_once(request.clone(), true)?;
    let connected_grant = controller.claim_permission(&request)?.unwrap();
    let decision = credential_approvals::approve_with_fullscreen_state(
        request.clone(),
        4242,
        CallerProcessTree::empty(),
        Arc::new(AtomicBool::new(false)),
        work_state.phase(WorkKind::Approval),
        &connected_grant,
        UserPreferences::default(),
        FullscreenGameState::ExclusiveFullscreen,
    )?;
    let ApprovalDecision::Shared(shared) = decision else {
        panic!("expected shared phone approval while desktop dialog is suppressed");
    };
    let pending = controller
        .credential_hub()
        .snapshot()
        .expect("phone should see pending approval request");
    let resolver = tokio::spawn({
        let shared = Arc::clone(&shared);
        async move {
            credential_approvals::resolve(shared, async {
                Ok(zeroize::Zeroizing::new(b"unexpected-desktop-read".to_vec()))
            })
            .await
        }
    });
    assert!(controller.supply(
        &initial.generation,
        &cert,
        &pending.request_id,
        zeroize::Zeroizing::new(b"synthetic-phone-approved".to_vec()),
    )?);
    let value = time::timeout(Duration::from_secs(2), resolver)
        .await??
        .expect("connected phone should complete approval without desktop dialog");
    assert_eq!(&*value, b"synthetic-phone-approved");
    Ok(())
}

#[path = "mobile_signing_tests.rs"]
mod mobile_signing_tests;
