use super::*;
use crate::broker::credential_approvals;
use crate::broker::signing::ArtifactSigner;
use crate::broker::signing::ENCRYPTED_KEYSTORE_CACHE_FILE_NAME;
use crate::broker::signing::EncryptedKeystoreCache;
use crate::broker::signing::SignedArtifactOutput;
use crate::broker::signing::artifact_integrity::verify_regular_file_and_hash;
use crate::broker::signing::p256_cosignature::verify_p256_cosignature;
use crate::broker::signing_approvals;
use crate::broker::work_kind::WorkKind;
use crate::broker::work_state::WorkState;
use crate::platform::caller_process_node::CallerProcessNode;
use crate::platform::caller_process_tree::CallerProcessTree;
use crate::platform::fullscreen_guard::FullscreenGameState;
use crate::protocol::FailureKind;
use crate::protocol::MAX_SIGNING_PFX_BASE64;
use crate::protocol::SensitivityTier;
use crate::protocol::SignArtifactRequest;
use crate::protocol::SignTlsRequest;
use sha2::Digest;
use sha2::Sha256;
use std::path::Path;
use std::sync::atomic::AtomicUsize;

struct PhoneOnlySigningApproval {
    controller: Arc<Controller>,
}

impl Approval for PhoneOnlySigningApproval {
    fn approve<'a>(
        &'a self,
        _request: &'a AcquireRequest,
        _pid: u32,
        _cancel: Arc<AtomicBool>,
        _work: WorkGuard,
    ) -> Pin<Box<dyn Future<Output = eyre::Result<bool>> + Send + 'a>> {
        Box::pin(async { Err(eyre::eyre!("desktop-only approve unexpected")) })
    }

    fn decision_with_caller<'a>(
        &'a self,
        request: &'a AcquireRequest,
        pid: u32,
        caller_tree: CallerProcessTree,
        cancel: Arc<AtomicBool>,
        work: WorkGuard,
    ) -> Pin<Box<dyn Future<Output = eyre::Result<ApprovalDecision>> + Send + 'a>> {
        Box::pin(async move {
            let grant = self
                .controller
                .claim_or_auto_grant(request)?
                .ok_or(FailureKind::ApprovalUnavailable)?;
            credential_approvals::approve_with_fullscreen_state(
                request.clone(),
                pid,
                caller_tree,
                cancel,
                work,
                &grant,
                UserPreferences::default(),
                FullscreenGameState::ExclusiveFullscreen,
            )
        })
    }

    fn signing_decision_with_context<'a>(
        &'a self,
        request: &'a SignArtifactRequest,
        pid: u32,
        caller_tree: CallerProcessTree,
        pfx_cached: bool,
        cancel: Arc<AtomicBool>,
        work: WorkGuard,
    ) -> Pin<Box<dyn Future<Output = eyre::Result<ApprovalDecision>> + Send + 'a>> {
        Box::pin(async move {
            signing_approvals::approve_signing_with_state(
                &self.controller,
                request,
                pid,
                caller_tree,
                pfx_cached,
                cancel,
                work,
                self.controller.effective_preferences(),
                FullscreenGameState::NotFullscreen,
                false,
            )
            .await
        })
    }

    fn tls_signing_decision_with_context<'a>(
        &'a self,
        request: &'a SignTlsRequest,
        pid: u32,
        caller_tree: CallerProcessTree,
        pfx_cached: bool,
        cancel: Arc<AtomicBool>,
        work: WorkGuard,
    ) -> Pin<Box<dyn Future<Output = eyre::Result<ApprovalDecision>> + Send + 'a>> {
        Box::pin(async move {
            signing_approvals::approve_tls_signing_with_state(
                &self.controller,
                request,
                pid,
                caller_tree,
                pfx_cached,
                cancel,
                work,
                self.controller.effective_preferences(),
                FullscreenGameState::NotFullscreen,
                false,
            )
            .await
        })
    }
}

#[derive(Debug, Default)]
struct RecordingArtifactSigner {
    calls: AtomicUsize,
    expected_pfx: Mutex<Vec<u8>>,
    expected_passphrase: Mutex<Vec<u8>>,
}

impl ArtifactSigner for RecordingArtifactSigner {
    fn sign<'a>(
        &'a self,
        request: &'a SignArtifactRequest,
        pfx_base64: &'a [u8],
        passphrase: &'a [u8],
    ) -> Pin<Box<dyn Future<Output = eyre::Result<SignedArtifactOutput>> + Send + 'a>> {
        Box::pin(async move {
            self.calls.fetch_add(1, Ordering::SeqCst);
            let exp_pfx = self.expected_pfx.lock().unwrap().clone();
            let exp_pass = self.expected_passphrase.lock().unwrap().clone();
            if !exp_pfx.is_empty() {
                eyre::ensure!(pfx_base64 == exp_pfx.as_slice(), "unexpected PFX bytes");
            }
            if !exp_pass.is_empty() {
                eyre::ensure!(
                    passphrase == exp_pass.as_slice(),
                    "unexpected passphrase bytes"
                );
            }
            let actual = verify_regular_file_and_hash(Path::new(&request.artifact_path))?;
            eyre::ensure!(
                actual.eq_ignore_ascii_case(&request.expected_sha256),
                "artifact SHA-256 mismatch"
            );
            let mut bytes = fs::read(&request.artifact_path)?;
            bytes.extend_from_slice(b"::SYNTHETIC_MOBILE_SIG");
            let dest = request
                .apk_output_path
                .as_deref()
                .map_or_else(|| PathBuf::from(&request.artifact_path), PathBuf::from);
            fs::write(&dest, &bytes)?;
            let signed_sha256 = format!("{:X}", Sha256::digest(&bytes));
            Ok(SignedArtifactOutput {
                signed_sha256,
                signer_thumbprint_sha256: "1".repeat(64),
                signer_subject: "CN=Synthetic Mobile Signer, O=TeamyTest".into(),
            })
        })
    }
}

struct MobileSigningHarness {
    _fixture: Fixture,
    dir: PathBuf,
    pfx_cache_path: PathBuf,
    controller: Arc<Controller>,
    adapter: Arc<credential_support::fake_adapter::FakeAdapter>,
    signer: Arc<RecordingArtifactSigner>,
    keystore_cache: Arc<EncryptedKeystoreCache>,
    client: Client,
    tls: TlsStream<TcpStream>,
    tls_task: JoinHandle<eyre::Result<()>>,
    server_task: JoinHandle<eyre::Result<()>>,
    session_id: String,
    seq: u64,
    cosigner: EphemeralP256Cosigner,
}

impl MobileSigningHarness {
    async fn start() -> eyre::Result<Self> {
        let fixture = Fixture::new();
        let dir = fixture.0.parent().unwrap().to_path_buf();
        let controller = fixture.controller();
        controller.arm()?;
        let initial = controller.record()?.unwrap();
        let (cert, key) = phone();
        controller.enroll(&initial.generation, &cert)?;
        *controller.pair_until.lock().unwrap() = None;

        let adapter = Arc::new(credential_support::fake_adapter::FakeAdapter::default());
        let signer = Arc::new(RecordingArtifactSigner::default());
        let pfx_cache_path = dir.join(ENCRYPTED_KEYSTORE_CACHE_FILE_NAME);
        let keystore_cache = Arc::new(EncryptedKeystoreCache::at_path(pfx_cache_path.clone())?);
        let engine = Arc::new(
            Engine::new(
                Arc::<credential_support::fake_adapter::FakeAdapter>::clone(&adapter),
                Arc::new(PhoneOnlySigningApproval {
                    controller: Arc::clone(&controller),
                }),
                Arc::new(credential_support::fake_storage::FakeStorage::default()),
            )
            .with_grant_store(Arc::new(GrantStore::at_path(dir.join("grants-v1.dpapi"))?))
            .with_keystore_cache(Arc::clone(&keystore_cache))
            .with_preferences(UserPreferences::default())
            .with_artifact_signer(Arc::<RecordingArtifactSigner>::clone(&signer)),
        );
        *engine.fixture_controller.lock().unwrap() = Some(Arc::clone(&controller));

        let endpoint = format!(
            r"\\.\pipe\teamy-broker-mobile-sign-test-{}",
            uuid::Uuid::new_v4()
        );
        let client = Client::new(None)?
            .with_endpoint(endpoint.clone())
            .with_deadlines(Duration::from_secs(2), Duration::from_secs(15));
        let serving = Arc::clone(&engine);
        let server_task = tokio::spawn(async move {
            server::serve_at(
                serving,
                teamy_cancellation::CancellationToken::new(),
                &endpoint,
                false,
            )
            .await
        });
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
        let reg =
            send_register_cosigner(&mut tls, &hello.session_id, 1, &cosigner.spki_b64).await?;
        assert_eq!(reg.accepted, Some(true));

        Ok(Self {
            _fixture: fixture,
            dir,
            pfx_cache_path,
            controller,
            adapter,
            signer,
            keystore_cache,
            client,
            tls,
            tls_task,
            server_task,
            session_id: hello.session_id,
            seq: 2,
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

    async fn supply_signing(
        &mut self,
        id: &str,
        passphrase: &[u8],
        pfx_base64: Option<&[u8]>,
        duration_seconds: Option<u64>,
    ) -> eyre::Result<message::Reply> {
        let msg = message::Message {
            version: 1,
            scope: SCOPE.into(),
            session_id: self.session_id.clone(),
            sequence: self.seq,
            operation: "supply-signing".into(),
            request_id: Some(id.to_owned()),
            decision: None,
            duration_seconds,
            cosigner_spki_b64: None,
            cosignature_b64: None,
            includes_pfx: Some(pfx_base64.is_some()),
        };
        self.seq += 1;
        wire::write(&mut self.tls, &msg).await?;
        wire::write_secret(&mut self.tls, passphrase).await?;
        if let Some(pfx) = pfx_base64 {
            wire::write_bounded_secret(&mut self.tls, pfx, MAX_SIGNING_PFX_BASE64).await?;
        }
        self.tls.flush().await?;
        wire::read(&mut self.tls).await
    }

    async fn decide(
        &mut self,
        id: &str,
        decision: &str,
        duration_seconds: Option<u64>,
    ) -> eyre::Result<message::Reply> {
        let reply = send_decide_with_duration(
            &mut self.tls,
            &self.session_id,
            self.seq,
            id,
            decision,
            duration_seconds,
        )
        .await?;
        self.seq += 1;
        Ok(reply)
    }

    async fn extend(&mut self, id: &str) -> eyre::Result<message::Reply> {
        let msg = message::Message {
            version: 1,
            scope: SCOPE.into(),
            session_id: self.session_id.clone(),
            sequence: self.seq,
            operation: "extend".into(),
            request_id: Some(id.to_owned()),
            decision: None,
            duration_seconds: None,
            cosigner_spki_b64: None,
            cosignature_b64: None,
            includes_pfx: None,
        };
        self.seq += 1;
        wire::write(&mut self.tls, &msg).await?;
        self.tls.flush().await?;
        wire::read(&mut self.tls).await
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

fn write_synthetic_artifact(dir: &Path, name: &str, contents: &[u8]) -> (PathBuf, String) {
    let path = dir.join(name);
    fs::write(&path, contents).unwrap();
    let hash = verify_regular_file_and_hash(&path).unwrap();
    (path, hash)
}

fn tier1_request(artifact: &Path, expected_sha256: String, purpose: &str) -> SignArtifactRequest {
    SignArtifactRequest {
        account: "synthetic-account".into(),
        pfx_secret_ref: "op://Synthetic/ServiceSigning/pfx_base64".into(),
        passphrase_secret_ref: "op://Synthetic/ServiceSigning/pfx_passphrase".into(),
        tier: SensitivityTier::PrivilegedServiceUpdate,
        artifact_path: artifact.to_string_lossy().into_owned(),
        expected_sha256,
        target_app: "teamy-mft-daemon".into(),
        purpose: purpose.into(),
        requesting_app: "teamy-broker-cli".into(),
        timestamp_url: None,
        apk_signing_alias: None,
        apk_expected_signer_sha256: None,
        apk_output_path: None,
    }
}

fn apk_request(artifact: &Path, expected_sha256: String, out: &Path) -> SignArtifactRequest {
    SignArtifactRequest {
        account: "synthetic-account".into(),
        pfx_secret_ref: "op://Synthetic/AndroidSigning/keystore_base64".into(),
        passphrase_secret_ref: "op://Synthetic/AndroidSigning/keystore_passphrase".into(),
        tier: SensitivityTier::AppCodeSigning,
        artifact_path: artifact.to_string_lossy().into_owned(),
        expected_sha256,
        target_app: "teamy-broker-android".into(),
        purpose: "Sign Android release APK v0.29".into(),
        requesting_app: "teamy-broker-android-release".into(),
        timestamp_url: None,
        apk_signing_alias: Some("teamy-broker-release".into()),
        apk_expected_signer_sha256: Some("c".repeat(64)),
        apk_output_path: Some(out.to_string_lossy().into_owned()),
    }
}

#[test]
fn supply_signing_message_validation_enforces_strict_bool_duration_and_fields() {
    let request_id = uuid::Uuid::new_v4().to_string();

    for valid_json in [
        format!(
            r#"{{"version":1,"scope":"{SCOPE}","session_id":"session","sequence":1,"operation":"supply-signing","request_id":"{request_id}","decision":null}}"#
        ),
        format!(
            r#"{{"version":1,"scope":"{SCOPE}","session_id":"session","sequence":1,"operation":"supply-signing","request_id":"{request_id}","decision":null,"includes_pfx":false}}"#
        ),
        format!(
            r#"{{"version":1,"scope":"{SCOPE}","session_id":"session","sequence":1,"operation":"supply-signing","request_id":"{request_id}","decision":null,"includes_pfx":true,"duration_seconds":600}}"#
        ),
        format!(
            r#"{{"version":1,"scope":"{SCOPE}","session_id":"session","sequence":1,"operation":"supply-signing","request_id":"{request_id}","decision":null,"includes_pfx":false,"duration_seconds":1800}}"#
        ),
    ] {
        let parsed = Message::from_json(&valid_json).unwrap();
        parsed.validate("session", 1).unwrap();
    }

    for invalid_json in [
        format!(
            r#"{{"version":1,"scope":"{SCOPE}","session_id":"session","sequence":1,"operation":"supply-signing","request_id":"{request_id}","decision":null,"includes_pfx":"true"}}"#
        ),
        format!(
            r#"{{"version":1,"scope":"{SCOPE}","session_id":"session","sequence":1,"operation":"supply-signing","request_id":"{request_id}","decision":null,"includes_pfx":1}}"#
        ),
        format!(
            r#"{{"version":1,"scope":"{SCOPE}","session_id":"session","sequence":1,"operation":"supply-signing","request_id":"{request_id}","decision":"approve"}}"#
        ),
        format!(
            r#"{{"version":1,"scope":"{SCOPE}","session_id":"session","sequence":1,"operation":"supply-signing","request_id":"{request_id}","decision":null,"cosignature_b64":"AQID"}}"#
        ),
        format!(
            r#"{{"version":1,"scope":"{SCOPE}","session_id":"session","sequence":1,"operation":"supply-signing","request_id":"{request_id}","decision":null,"duration_seconds":123}}"#
        ),
        format!(
            r#"{{"version":1,"scope":"{SCOPE}","session_id":"session","sequence":1,"operation":"poll","request_id":null,"decision":null,"includes_pfx":false}}"#
        ),
        format!(
            r#"{{"version":1,"scope":"{SCOPE}","session_id":"session","sequence":1,"operation":"supply","request_id":"{request_id}","decision":null,"includes_pfx":false}}"#
        ),
        format!(
            r#"{{"version":1,"scope":"{SCOPE}","session_id":"session","sequence":1,"operation":"decide","request_id":"{request_id}","decision":"approve","includes_pfx":false}}"#
        ),
    ] {
        if let Ok(parsed) = Message::from_json(&invalid_json) {
            drop(parsed.validate("session", 1).unwrap_err());
        }
    }
}

#[tokio::test]
async fn auto_route_acquire_respects_connection_preference_and_excludes_fixtures()
-> eyre::Result<()> {
    let (fixture, controller, request) = credential_fixture()?;
    let home = AppHome(fixture.0.parent().unwrap().to_path_buf());
    let (cert, key) = phone();
    controller.revoke()?;
    controller.arm()?;
    let initial = controller.record()?.unwrap();
    controller.enroll(&initial.generation, &cert)?;
    *controller.pair_until.lock().unwrap() = None;

    // Disconnected phone never auto-routes -> desktop fallback.
    assert!(!controller.is_connected());
    assert!(controller.claim_or_auto_grant(&request)?.is_none());

    let (mut tls, tls_task) = connect(
        Arc::clone(&controller),
        controller.record()?.unwrap(),
        cert,
        key,
    )
    .await?;
    let _hello: message::Reply = wire::read(&mut tls).await?;
    assert!(controller.can_auto_route()?);
    let auto_grant = controller.claim_or_auto_grant(&request)?.unwrap();
    assert!(auto_grant.supply && !auto_grant.synthetic_fixture);

    // Synthetic fixtures are never auto-routed even when connected.
    assert!(
        controller
            .claim_or_auto_grant(&synthetic_credential_fixture::request())?
            .is_none()
    );

    // Explicit opt-out via preferences disables auto-route while keeping explicit authorize_once.
    let disabled = UserPreferences {
        auto_route_to_connected_phone: false,
        ..UserPreferences::default()
    };
    disabled.save(&home)?;
    assert!(!controller.can_auto_route()?);
    assert!(controller.claim_or_auto_grant(&request)?.is_none());
    controller.authorize_once(request.clone(), false)?;
    let explicit = controller.claim_or_auto_grant(&request)?.unwrap();
    assert!(!explicit.supply);

    drop(tls);
    drop(tls_task.await?.unwrap_err());
    Ok(())
}

#[tokio::test]
async fn auto_route_acquire_supplies_from_phone_with_caller_chain_and_zero_desktop_op()
-> eyre::Result<()> {
    let (_fixture, controller, request) = credential_fixture()?;
    let (cert, key) = phone();
    controller.revoke()?;
    controller.arm()?;
    let initial = controller.record()?.unwrap();
    controller.enroll(&initial.generation, &cert)?;
    *controller.pair_until.lock().unwrap() = None;

    let (mut tls, tls_task) = connect(
        Arc::clone(&controller),
        controller.record()?.unwrap(),
        cert,
        key,
    )
    .await?;
    let hello: message::Reply = wire::read(&mut tls).await?;

    let adapter = Arc::new(credential_support::fake_adapter::FakeAdapter::default());
    let engine = Arc::new(Engine::new(
        Arc::<credential_support::fake_adapter::FakeAdapter>::clone(&adapter),
        Arc::new(PhoneOnlySigningApproval {
            controller: Arc::clone(&controller),
        }),
        Arc::new(credential_support::fake_storage::FakeStorage::default()),
    ));
    let caller_tree = CallerProcessTree {
        nodes: vec![
            CallerProcessNode {
                pid: 1000,
                name: "pwsh.exe".into(),
            },
            CallerProcessNode {
                pid: 2000,
                name: "teamy-broker.exe".into(),
            },
        ],
    };

    let acquire_task = tokio::spawn({
        let engine = Arc::clone(&engine);
        let request = request.clone();
        async move {
            engine
                .acquire_with_caller(request, 2000, caller_tree, Arc::new(AtomicBool::new(false)))
                .await
        }
    });

    let (snapshot, seq) = time::timeout(Duration::from_secs(2), async {
        let mut seq = 1_u64;
        loop {
            let reply = send(&mut tls, &hello.session_id, seq, None, None).await?;
            seq += 1;
            if let Some(pending) = reply.pending {
                return Ok::<_, eyre::Report>((pending, seq));
            }
            time::sleep(Duration::from_millis(15)).await;
        }
    })
    .await??;
    assert_eq!(snapshot.kind, "credential-use-v1");
    let ctx = snapshot.credential.unwrap();
    assert!(ctx.supply && !ctx.synthetic_fixture);
    assert_eq!(
        ctx.caller_chain.as_deref(),
        Some("pwsh.exe \u{203a} teamy-broker.exe (PID 2000)")
    );

    let supply_msg = message::Message {
        version: 1,
        scope: SCOPE.into(),
        session_id: hello.session_id.clone(),
        sequence: seq,
        operation: "supply".into(),
        request_id: Some(snapshot.request_id),
        decision: None,
        duration_seconds: None,
        cosigner_spki_b64: None,
        cosignature_b64: None,
        includes_pfx: None,
    };
    wire::write(&mut tls, &supply_msg).await?;
    wire::write_secret(&mut tls, b"synthetic-mobile-1p-secret").await?;
    let supply_reply: message::Reply = wire::read(&mut tls).await?;
    assert_eq!(supply_reply.accepted, Some(true));

    let grant = acquire_task.await??;
    assert_eq!(&*grant.bytes, b"synthetic-mobile-1p-secret");
    assert_eq!(adapter.calls.load(Ordering::SeqCst), 0);

    drop(tls);
    drop(tls_task.await?.unwrap_err());
    Ok(())
}

#[tokio::test]
async fn phone_signing_cold_cache_caches_encrypted_pfx_and_warm_cache_uses_passphrase_only()
-> eyre::Result<()> {
    let mut harness = MobileSigningHarness::start().await?;
    let tier1_pfx = b"U3ludGhldGljVGllcjFFbmNyeXB0ZWRQRlg=";
    let tier1_pass = b"synthetic-tier1-passphrase";
    *harness.signer.expected_pfx.lock().unwrap() = tier1_pfx.to_vec();
    *harness.signer.expected_passphrase.lock().unwrap() = tier1_pass.to_vec();

    // 1. Cold cache: passphrase-only and out-of-tier duration fail closed; PFX+passphrase succeeds.
    let (bin1, hash1) = write_synthetic_artifact(&harness.dir, "teamy-mft-v1.exe", b"daemon-v1");
    let req1 = tier1_request(&bin1, hash1.clone(), "Cold-cache mobile Tier 1 sign");
    let call1 = tokio::spawn({
        let client = harness.client.clone();
        async move { client.sign_artifact(req1).await }
    });
    let pending1 = harness.poll_pending().await?;
    assert_eq!(pending1.kind, "sign-artifact-v1");
    let ctx1 = pending1.signing.as_ref().unwrap();
    assert!(!ctx1.pfx_cached && !ctx1.is_apk);
    assert_eq!(ctx1.expected_sha256, Some(hash1.to_ascii_uppercase()));
    assert_eq!(ctx1.max_grant_duration_seconds, Some(1_800));

    assert_eq!(
        harness
            .supply_signing(&pending1.request_id, tier1_pass, None, None)
            .await?
            .accepted,
        Some(false)
    );
    assert_eq!(
        harness
            .supply_signing(
                &pending1.request_id,
                tier1_pass,
                Some(tier1_pfx),
                Some(3_600)
            )
            .await?
            .accepted,
        Some(false)
    );
    assert_eq!(
        harness
            .supply_signing(&pending1.request_id, tier1_pass, Some(tier1_pfx), None)
            .await?
            .accepted,
        Some(true)
    );
    let signed1 = call1.await??;
    assert!(!signed1.used_remembered_grant);
    assert_eq!(signed1.grant_expires_unix_ms, None);
    assert_eq!(harness.adapter.calls.load(Ordering::SeqCst), 0);

    // Security invariant: DPAPI PFX cache persists encrypted PFX only, NEVER passphrase.
    let disk = fs::read(&harness.pfx_cache_path)?;
    assert!(!disk.windows(tier1_pass.len()).any(|w| w == tier1_pass));
    assert!(!disk.windows(tier1_pfx.len()).any(|w| w == tier1_pfx));
    assert_eq!(
        EncryptedKeystoreCache::at_path(harness.pfx_cache_path.clone())?
            .get(
                "synthetic-account",
                "op://Synthetic/ServiceSigning/pfx_base64"
            )?
            .unwrap()
            .as_slice(),
        tier1_pfx
    );

    // 2. Warm cache: passphrase-only succeeds with zero desktop op calls!
    let (bin2, hash2) = write_synthetic_artifact(&harness.dir, "teamy-mft-v2.exe", b"daemon-v2");
    let req2 = tier1_request(&bin2, hash2, "Warm-cache mobile Tier 1 sign");
    let call2 = tokio::spawn({
        let client = harness.client.clone();
        async move { client.sign_artifact(req2).await }
    });
    let pending2 = harness.poll_pending().await?;
    assert!(pending2.signing.as_ref().unwrap().pfx_cached);
    assert_eq!(
        harness
            .supply_signing(&pending2.request_id, tier1_pass, None, None)
            .await?
            .accepted,
        Some(true)
    );
    let _signed2 = call2.await??;
    assert_eq!(harness.adapter.calls.load(Ordering::SeqCst), 0);
    assert_eq!(harness.signer.calls.load(Ordering::SeqCst), 2);

    harness.shutdown().await
}

#[tokio::test]
async fn phone_signing_tier1_iteration_window_and_phase4_hardware_cosign_compose()
-> eyre::Result<()> {
    let mut harness = MobileSigningHarness::start().await?;
    let tier1_pfx = b"U3ludGhldGljVGllcjFFbmNyeXB0ZWRQRlg=";
    let tier1_pass = b"synthetic-tier1-passphrase";
    *harness.signer.expected_pfx.lock().unwrap() = tier1_pfx.to_vec();
    *harness.signer.expected_passphrase.lock().unwrap() = tier1_pass.to_vec();
    harness.keystore_cache.put(
        "synthetic-account",
        "op://Synthetic/ServiceSigning/pfx_base64",
        tier1_pfx,
        wire::unix_ms()?,
    )?;

    // Step 1: Passphrase-only mobile Tier 1 sign with explicit 10m iteration window.
    let (bin1, hash1) = write_synthetic_artifact(&harness.dir, "teamy-mft-1.exe", b"daemon-1");
    let req1 = tier1_request(&bin1, hash1, "Tier 1 sign + Phase 4 co-sign");
    let call1 = tokio::spawn({
        let client = harness.client.clone();
        async move { client.sign_artifact(req1).await }
    });
    let pending1 = harness.poll_pending().await?;
    assert!(pending1.signing.as_ref().unwrap().pfx_cached);
    assert_eq!(
        harness
            .supply_signing(&pending1.request_id, tier1_pass, None, Some(600))
            .await?
            .accepted,
        Some(true)
    );
    let signed1 = call1.await??;
    assert!(signed1.grant_expires_unix_ms.is_some());
    assert_eq!(harness.adapter.calls.load(Ordering::SeqCst), 0);

    // Step 2: Immediate Phase 4 hardware ECDSA P-256 co-signing over the post-sign digest.
    let manifest = SignedUpdateManifest {
        schema_version: SignedUpdateManifest::SCHEMA_VERSION,
        target_service: "teamy-mft-daemon".into(),
        app_version: "0.8.0".into(),
        git_revision: "abcdef12".into(),
        build_unix_ms: 1_770_000_000_001,
        update_sequence: 43,
        exe_sha256: signed1.signed_sha256.clone(),
    };
    let cosign_call = tokio::spawn({
        let client = harness.client.clone();
        let manifest = manifest.clone();
        async move { client.phone_cosign_manifest(manifest).await }
    });
    let pending_cosign = harness.poll_pending().await?;
    assert_eq!(pending_cosign.kind, "update-cosign-v1");
    let payload = manifest.canonical_signing_payload()?;
    let sig = harness.cosigner.sign_der_b64(&payload)?;
    assert_eq!(
        harness
            .cosign(&pending_cosign.request_id, "approve", Some(&sig))
            .await?
            .accepted,
        Some(true)
    );
    let cosign_result = cosign_call.await??;
    verify_p256_cosignature(
        &cosign_result.cosigner_spki_b64,
        &payload,
        &cosign_result.cosignature_b64,
    )?;

    // Build 2 inside the 10-minute iteration window signs with zero re-prompt and zero desktop op.
    let (bin2, hash2) = write_synthetic_artifact(&harness.dir, "teamy-mft-2.exe", b"daemon-2");
    let signed2 = harness
        .client
        .sign_artifact(tier1_request(&bin2, hash2, "Tier 1 sign + Phase 4 co-sign"))
        .await?;
    assert!(signed2.used_remembered_grant);
    assert_eq!(harness.adapter.calls.load(Ordering::SeqCst), 0);
    assert_eq!(
        harness
            .client
            .revoke_remembered_grants(None)
            .await?
            .revoked_count,
        1
    );

    harness.shutdown().await
}

#[tokio::test]
async fn phone_signing_apk_cold_and_warm_cache_without_desktop_op() -> eyre::Result<()> {
    let mut harness = MobileSigningHarness::start().await?;
    let apk_p12 = b"U3ludGhldGljQW5kcm9pZEtleXN0b3JlUDEy";
    let apk_pass = b"synthetic-apk-passphrase";
    *harness.signer.expected_pfx.lock().unwrap() = apk_p12.to_vec();
    *harness.signer.expected_passphrase.lock().unwrap() = apk_pass.to_vec();

    let (apk1, hash1) = write_synthetic_artifact(&harness.dir, "aligned-1.apk", b"apk-v1");
    let out1 = harness.dir.join("signed-1.apk");
    let req1 = apk_request(&apk1, hash1, &out1);
    let call1 = tokio::spawn({
        let client = harness.client.clone();
        async move { client.sign_artifact(req1).await }
    });
    let pending1 = harness.poll_pending().await?;
    let ctx1 = pending1.signing.as_ref().unwrap();
    assert!(ctx1.is_apk && !ctx1.pfx_cached);
    assert_eq!(
        ctx1.apk_signing_alias.as_deref(),
        Some("teamy-broker-release")
    );
    assert_eq!(
        harness
            .supply_signing(&pending1.request_id, apk_pass, Some(apk_p12), None)
            .await?
            .accepted,
        Some(true)
    );
    let signed1 = call1.await??;
    assert_eq!(signed1.tier, SensitivityTier::AppCodeSigning);
    assert!(out1.is_file());

    // Second APK build sees pfx_cached=true and uses passphrase only.
    let (apk2, hash2) = write_synthetic_artifact(&harness.dir, "aligned-2.apk", b"apk-v2");
    let out2 = harness.dir.join("signed-2.apk");
    let req2 = apk_request(&apk2, hash2, &out2);
    let call2 = tokio::spawn({
        let client = harness.client.clone();
        async move { client.sign_artifact(req2).await }
    });
    let pending2 = harness.poll_pending().await?;
    assert!(pending2.signing.as_ref().unwrap().pfx_cached);
    assert_eq!(
        harness
            .supply_signing(&pending2.request_id, apk_pass, None, None)
            .await?
            .accepted,
        Some(true)
    );
    let _signed2 = call2.await??;
    assert!(out2.is_file());
    assert_eq!(harness.adapter.calls.load(Ordering::SeqCst), 0);

    harness.shutdown().await
}

fn tier2_app_request(artifact: &Path, expected_sha256: String) -> SignArtifactRequest {
    SignArtifactRequest {
        account: "synthetic-account".into(),
        pfx_secret_ref: "op://Synthetic/AppSigning/pfx_base64".into(),
        passphrase_secret_ref: "op://Synthetic/AppSigning/pfx_passphrase".into(),
        tier: SensitivityTier::AppCodeSigning,
        artifact_path: artifact.to_string_lossy().into_owned(),
        expected_sha256,
        target_app: "teamy-mover".into(),
        purpose: "Verify phone decide outcomes".into(),
        requesting_app: "teamy-broker-cli".into(),
        timestamp_url: None,
        apk_signing_alias: None,
        apk_expected_signer_sha256: None,
        apk_output_path: None,
    }
}

#[tokio::test]
async fn phone_signing_desktop_read_populates_encrypted_pfx_cache_and_handles_deny_cancel()
-> eyre::Result<()> {
    let mut harness = MobileSigningHarness::start().await?;
    let (bin, hash) = write_synthetic_artifact(&harness.dir, "probe-app.exe", b"probe-v1");

    // 1. Phone taps "Use Desktop 1Password" -> reads desktop adapter & populates encrypted PFX cache.
    let desktop_call = tokio::spawn({
        let client = harness.client.clone();
        let req = tier2_app_request(&bin, hash);
        async move { client.sign_artifact(req).await }
    });
    let pending = harness.poll_pending().await?;
    assert_eq!(
        harness
            .decide(&pending.request_id, "approve", None)
            .await?
            .accepted,
        Some(true)
    );
    let _signed = desktop_call.await??;
    assert_eq!(harness.adapter.calls.load(Ordering::SeqCst), 2);
    assert!(
        harness
            .keystore_cache
            .get("synthetic-account", "op://Synthetic/AppSigning/pfx_base64")?
            .is_some()
    );

    // 2. Deny -> UserDenied; Cancel -> RequestCancelled.
    let (bin2, hash2) = write_synthetic_artifact(&harness.dir, "probe-app-2.exe", b"probe-v2");
    for (decision, expected_kind) in [
        ("deny", FailureKind::UserDenied),
        ("cancel", FailureKind::RequestCancelled),
    ] {
        let req = tier2_app_request(&bin2, hash2.clone());
        let call = tokio::spawn({
            let client = harness.client.clone();
            async move { client.sign_artifact(req).await }
        });
        let p = harness.poll_pending().await?;
        assert_eq!(
            harness
                .decide(&p.request_id, decision, None)
                .await?
                .accepted,
            Some(true)
        );
        assert_eq!(
            call.await?.unwrap_err().downcast_ref::<FailureKind>(),
            Some(&expected_kind)
        );
    }

    harness.shutdown().await
}

#[tokio::test]
async fn phone_signing_handles_timeout_and_revocation_fail_closed() -> eyre::Result<()> {
    let mut harness = MobileSigningHarness::start().await?;
    let (bin, hash) = write_synthetic_artifact(&harness.dir, "probe-timeout.exe", b"probe-v2");

    // 1. Timeout -> ApprovalTimedOut.
    let timeout_req = tier2_app_request(&bin, hash.clone());
    let timeout_call = tokio::spawn({
        let client = harness.client.clone();
        async move { client.sign_artifact(timeout_req).await }
    });
    let tp = harness.poll_pending().await?;
    harness
        .controller
        .signing_hub
        .active(&tp.request_id)
        .unwrap()
        .expire_for_test();
    assert_eq!(
        timeout_call
            .await?
            .unwrap_err()
            .downcast_ref::<FailureKind>(),
        Some(&FailureKind::ApprovalTimedOut)
    );

    // 2. Phone revocation cancels active signing request fail-closed.
    let work_state = Arc::new(WorkState::default());
    let revoke_req = tier2_app_request(&bin, hash);
    let revoke_call = tokio::spawn({
        let controller = Arc::clone(&harness.controller);
        let work = work_state.phase(WorkKind::Approval);
        async move {
            signing_approvals::approve_signing_with_state(
                &controller,
                &revoke_req,
                10,
                CallerProcessTree::empty(),
                true,
                Arc::new(AtomicBool::new(false)),
                work,
                UserPreferences::default(),
                FullscreenGameState::NotFullscreen,
                false,
            )
            .await
        }
    });
    let _rp = harness.poll_pending().await?;
    harness.controller.revoke()?;
    assert_eq!(
        revoke_call
            .await?
            .unwrap_err()
            .downcast_ref::<FailureKind>(),
        Some(&FailureKind::RequestCancelled)
    );

    harness.shutdown().await
}

#[tokio::test]
async fn acquire_deadline_extensions_sync_between_desktop_server_and_phone() -> eyre::Result<()> {
    let mut harness = MobileSigningHarness::start().await?;
    let acquire_req = AcquireRequest {
        account: "synthetic-account".into(),
        secret_ref: "op://Synthetic/DeadlineSync/token".into(),
        requesting_app: "synthetic-cli".into(),
        purpose: "Verify authoritative acquire deadline sync".into(),
        destination: "https://api.example.invalid/v1/sync".into(),
        backend: Backend::Memory,
    };
    let acquire_call = tokio::spawn({
        let client = harness.client.clone();
        async move { client.acquire(acquire_req).await }
    });
    let initial = harness.poll_pending().await?;
    assert_eq!(initial.kind, "credential-use-v1");
    assert!(initial.started_unix_ms > 0);
    assert_eq!(initial.extension_count, 0);
    assert_eq!(initial.extension_added_secs, 0);

    // Desktop +30s updates the authoritative server deadline and phone snapshot immediately.
    assert!(
        harness
            .controller
            .credential_hub()
            .extend_deadline(&initial.request_id, Duration::from_secs(30))
    );
    let after_desktop = harness.poll_pending().await?;
    assert_eq!(after_desktop.request_id, initial.request_id);
    assert_eq!(after_desktop.started_unix_ms, initial.started_unix_ms);
    assert_eq!(
        after_desktop.expires_unix_ms,
        initial.expires_unix_ms + 30_000
    );
    assert_eq!(after_desktop.extension_count, 1);
    assert_eq!(after_desktop.extension_added_secs, 30);

    // Phone +30s extends and immediately returns the updated snapshot in the reply.
    let after_phone = harness.extend(&initial.request_id).await?;
    assert_eq!(after_phone.accepted, Some(true));
    let phone_snap = after_phone.pending.expect("active acquire snapshot");
    assert_eq!(phone_snap.started_unix_ms, initial.started_unix_ms);
    assert_eq!(phone_snap.expires_unix_ms, initial.expires_unix_ms + 60_000);
    assert_eq!(phone_snap.extension_count, 2);
    assert_eq!(phone_snap.extension_added_secs, 60);

    let supply_msg = message::Message {
        version: 1,
        scope: SCOPE.into(),
        session_id: harness.session_id.clone(),
        sequence: harness.seq,
        operation: "supply".into(),
        request_id: Some(initial.request_id.clone()),
        decision: None,
        duration_seconds: None,
        cosigner_spki_b64: None,
        cosignature_b64: None,
        includes_pfx: None,
    };
    harness.seq += 1;
    wire::write(&mut harness.tls, &supply_msg).await?;
    wire::write_secret(&mut harness.tls, b"synthetic-extended-secret").await?;
    harness.tls.flush().await?;
    let supply_reply: message::Reply = wire::read(&mut harness.tls).await?;
    assert_eq!(supply_reply.accepted, Some(true));
    let secret = acquire_call.await??;
    assert_eq!(secret.expose(<[u8]>::to_vec)?, b"synthetic-extended-secret");

    harness.shutdown().await
}

#[tokio::test]
async fn signing_deadline_extensions_sync_up_to_cap() -> eyre::Result<()> {
    let mut harness = MobileSigningHarness::start().await?;
    let (exe, hash) = write_synthetic_artifact(&harness.dir, "tier1-sync.exe", b"tier1-v1");
    let sign_req = SignArtifactRequest {
        account: "synthetic-account".into(),
        pfx_secret_ref: "op://Synthetic/ServiceSync/pfx_base64".into(),
        passphrase_secret_ref: "op://Synthetic/ServiceSync/pfx_passphrase".into(),
        tier: SensitivityTier::PrivilegedServiceUpdate,
        artifact_path: exe.to_string_lossy().into_owned(),
        expected_sha256: hash,
        target_app: "teamy-mft-daemon".into(),
        purpose: "Verify Tier 1 signing deadline sync".into(),
        requesting_app: "teamy-broker-cli".into(),
        timestamp_url: None,
        apk_signing_alias: None,
        apk_expected_signer_sha256: None,
        apk_output_path: None,
    };
    let sign_call = tokio::spawn({
        let client = harness.client.clone();
        async move { client.sign_artifact(sign_req).await }
    });
    let initial = harness.poll_pending().await?;
    assert_eq!(initial.kind, "sign-artifact-v1");
    assert_eq!(initial.expires_unix_ms, initial.started_unix_ms + 180_000);

    let pending_signing = harness
        .controller
        .signing_hub
        .active(&initial.request_id)
        .expect("active signing request");
    assert_eq!(
        pending_signing.extend_deadline(Duration::from_secs(30)),
        Duration::from_secs(30)
    );
    let after_desktop = harness.poll_pending().await?;
    assert_eq!(after_desktop.started_unix_ms, initial.started_unix_ms);
    assert_eq!(
        after_desktop.expires_unix_ms,
        initial.expires_unix_ms + 30_000
    );
    assert_eq!(after_desktop.extension_count, 1);
    assert_eq!(after_desktop.extension_added_secs, 30);

    for expected_count in 2_u32..=4 {
        let reply = harness.extend(&initial.request_id).await?;
        assert_eq!(reply.accepted, Some(true));
        let snap = reply.pending.expect("active signing snapshot");
        assert_eq!(snap.started_unix_ms, initial.started_unix_ms);
        assert_eq!(snap.extension_count, expected_count);
        assert_eq!(snap.extension_added_secs, u64::from(expected_count) * 30);
        assert_eq!(
            snap.expires_unix_ms,
            initial.expires_unix_ms + u64::from(expected_count) * 30_000
        );
    }
    let capped = harness.extend(&initial.request_id).await?;
    assert_eq!(capped.accepted, Some(false));
    let capped_snap = capped.pending.expect("capped signing snapshot");
    assert_eq!(capped_snap.extension_count, 4);
    assert_eq!(capped_snap.extension_added_secs, 120);
    assert_eq!(
        capped_snap.expires_unix_ms,
        initial.started_unix_ms + 300_000
    );

    assert_eq!(
        harness
            .supply_signing(
                &initial.request_id,
                b"synthetic-pass",
                Some(b"SYNTHETIC_PFX_BASE64"),
                None,
            )
            .await?
            .accepted,
        Some(true)
    );
    let _signed = sign_call.await??;
    harness.shutdown().await
}

#[tokio::test]
async fn cosign_keeps_fixed_deadline_and_rejects_extend() -> eyre::Result<()> {
    let mut harness = MobileSigningHarness::start().await?;
    let manifest = SignedUpdateManifest {
        schema_version: SignedUpdateManifest::SCHEMA_VERSION,
        target_service: "teamy-mft-daemon".into(),
        app_version: "0.30.0".into(),
        git_revision: "deadbeef".into(),
        build_unix_ms: wire::unix_ms()?,
        update_sequence: 1,
        exe_sha256: "b".repeat(64),
    };
    let cosign_pending = harness
        .controller
        .begin_cosign(manifest, Arc::new(AtomicBool::new(false)))?;
    let cosign_snap = harness.poll_pending().await?;
    assert_eq!(cosign_snap.kind, "update-cosign-v1");
    assert!(cosign_snap.started_unix_ms > 0);
    let cosign_ext = harness.extend(&cosign_snap.request_id).await?;
    assert_eq!(cosign_ext.accepted, Some(false));
    assert_eq!(
        cosign_ext
            .pending
            .expect("cosign still active")
            .expires_unix_ms,
        cosign_snap.expires_unix_ms
    );
    cosign_pending.invalidate();
    harness.shutdown().await
}

#[tokio::test]
async fn extended_signing_session_stays_alive_past_original_deadline() -> eyre::Result<()> {
    use crate::broker::approval_deadline::ApprovalDeadline;
    use crate::protocol::SigningContext;

    let signing_deadline = Arc::new(ApprovalDeadline::new(
        Duration::from_millis(150),
        Duration::from_secs(300),
    )?);
    let sign_req = SignArtifactRequest {
        account: "synthetic-account".into(),
        pfx_secret_ref: "op://Synthetic/ShortSign/pfx_base64".into(),
        passphrase_secret_ref: "op://Synthetic/ShortSign/pfx_passphrase".into(),
        tier: SensitivityTier::PrivilegedServiceUpdate,
        artifact_path: r"C:\Temp\short-sign.exe".into(),
        expected_sha256: "c".repeat(64),
        target_app: "teamy-mft-daemon".into(),
        purpose: "Prove signing wait honors extension past original deadline".into(),
        requesting_app: "teamy-broker-cli".into(),
        timestamp_url: None,
        apk_signing_alias: None,
        apk_expected_signer_sha256: None,
        apk_output_path: None,
    };
    let sign_ctx = SigningContext::from_request(&sign_req, 1234, true, None, None, Some(1800))?;
    let pending_sign = Arc::new(PendingSigning::with_deadline(
        "gen-1".into(),
        sign_ctx,
        Arc::new(AtomicBool::new(false)),
        signing_deadline,
    ));
    let initial = pending_sign.snapshot();
    let sign_waiter = tokio::spawn({
        let pending = Arc::clone(&pending_sign);
        async move { pending.wait().await }
    });
    time::sleep(Duration::from_millis(40)).await;
    assert_eq!(
        pending_sign.extend_deadline(Duration::from_secs(30)),
        Duration::from_secs(30)
    );
    time::sleep(Duration::from_millis(220)).await;
    assert!(
        !pending_sign.is_resolved(),
        "extended signing session must stay alive past its original deadline"
    );
    let extended = pending_sign.snapshot();
    assert_eq!(extended.started_unix_ms, initial.started_unix_ms);
    assert_eq!(extended.expires_unix_ms, initial.expires_unix_ms + 30_000);
    assert_eq!(extended.extension_count, 1);
    assert_eq!(extended.extension_added_secs, 30);
    assert!(pending_sign.resolve_desktop_read(ApprovalDuration::Once15m));
    assert!(matches!(
        sign_waiter.await?,
        SigningApprovalOutcome::DesktopRead(ApprovalDuration::Once15m)
    ));
    Ok(())
}

#[tokio::test]
async fn extended_acquire_session_stays_alive_past_original_deadline() -> eyre::Result<()> {
    use crate::broker::approval_deadline::ApprovalDeadline;
    use crate::protocol::credential_context::CredentialContext;

    let acquire_deadline = Arc::new(ApprovalDeadline::new(
        Duration::from_millis(150),
        Duration::from_secs(300),
    )?);
    let hub = SharedPreviewHub::default();
    let acquire_ctx = CredentialContext {
        request: AcquireRequest {
            account: "synthetic-account".into(),
            secret_ref: "op://Synthetic/ShortAcquire/token".into(),
            requesting_app: "synthetic-cli".into(),
            purpose: "Prove acquire resolve honors extension past original deadline".into(),
            destination: "https://api.example.invalid/short".into(),
            backend: Backend::Memory,
        },
        supply: true,
        synthetic_fixture: false,
        connected_process_id: 5678,
        provider_state: "idle".into(),
        max_grant_duration_seconds: Some(3600),
        sensitivity_tier: Some(SensitivityTier::StandardSecret),
        display_label: None,
        caller_chain: None,
    };
    let shared = hub.begin_credential_with_deadline(
        Arc::new(AtomicBool::new(false)),
        acquire_ctx,
        acquire_deadline,
    )?;
    let initial = hub.snapshot().expect("initial acquire snapshot");
    let resolver = tokio::spawn({
        let shared = Arc::clone(&shared);
        async move {
            credential_approvals::resolve(shared, async {
                Err(eyre::eyre!("unused desktop provider"))
            })
            .await
        }
    });
    time::sleep(Duration::from_millis(40)).await;
    assert_eq!(
        shared.extend_deadline(Duration::from_secs(30)),
        Duration::from_secs(30)
    );
    time::sleep(Duration::from_millis(220)).await;
    let extended = hub
        .snapshot()
        .expect("extended acquire snapshot must stay live on phone past original deadline");
    assert_eq!(extended.started_unix_ms, initial.started_unix_ms);
    assert_eq!(extended.expires_unix_ms, initial.expires_unix_ms + 30_000);
    assert_eq!(extended.extension_count, 1);
    assert_eq!(extended.extension_added_secs, 30);
    assert!(hub.supply(
        &initial.request_id,
        zeroize::Zeroizing::new(b"synthetic-late-supply".to_vec()),
    ));
    let supplied_secret = resolver.await??;
    assert_eq!(supplied_secret.as_slice(), b"synthetic-late-supply");
    shared.publication_valid()?;
    Ok(())
}

fn local_tls_request(
    cert: &Path,
    key: &Path,
    expected_ca_sha256: &str,
    purpose: &str,
) -> SignTlsRequest {
    SignTlsRequest {
        account: "synthetic-account".into(),
        ca_pfx_secret_ref: "op://Synthetic/RootCA/pfx_base64".into(),
        ca_passphrase_secret_ref: "op://Synthetic/RootCA/pfx_passphrase".into(),
        expected_ca_sha256: Some(expected_ca_sha256.to_owned()),
        cert_out_path: cert.to_string_lossy().into_owned(),
        key_out_path: key.to_string_lossy().into_owned(),
        common_name: "localhost".into(),
        dns_names: vec!["localhost".into()],
        ip_addresses: vec!["127.0.0.1".into(), "::1".into()],
        validity_days: 395,
        target_app: "teamy-downloader".into(),
        purpose: purpose.into(),
        requesting_app: "teamy-broker-cli".into(),
    }
}

fn assert_local_tls_pending_context(
    pending: &SharedPreviewSnapshot,
    expected_key_path: &Path,
    expected_ca_sha256: &str,
    expected_cached: bool,
) {
    assert_eq!(pending.kind, "sign-artifact-v1");
    let ctx = pending.signing.as_ref().expect("signing context");
    assert_eq!(ctx.tier, SensitivityTier::LocalTlsCertificate);
    assert_eq!(ctx.pfx_cached, expected_cached);
    assert!(!ctx.is_apk);
    assert_eq!(ctx.expected_sha256, None);
    assert_eq!(ctx.max_grant_duration_seconds, Some(0));
    assert_eq!(ctx.tls_common_name.as_deref(), Some("localhost"));
    assert_eq!(
        ctx.tls_sans.as_deref(),
        Some("DNS:localhost, IP:127.0.0.1, IP:::1")
    );
    assert_eq!(ctx.tls_validity_days, Some(395));
    assert_eq!(
        ctx.tls_key_out_path.as_deref(),
        Some(expected_key_path.to_string_lossy().as_ref())
    );
    assert_eq!(
        ctx.tls_expected_ca_sha256.as_deref(),
        Some(expected_ca_sha256)
    );
}

#[tokio::test]
async fn phone_signing_local_tls_cold_and_warm_cache_enforces_single_use_and_issues_real_cert()
-> eyre::Result<()> {
    use crate::broker::signing::tls_test_support::generate_synthetic_p384_pfx;

    let mut harness = MobileSigningHarness::start().await?;
    let ca = generate_synthetic_p384_pfx(
        "Teamy Synthetic Mobile Test Root CA",
        "synthetic-ca-mobile-pass",
        true,
    )?;
    let pass = ca.passphrase.as_bytes();
    let pfx = ca.pfx_base64.as_bytes();

    // Cold cache: passphrase-only and remembered durations fail closed; PFX+passphrase succeeds.
    let cert1 = harness.dir.join("tls-1").join("localhost.crt");
    let key1 = harness.dir.join("tls-1").join("localhost.key");
    let req1 = local_tls_request(&cert1, &key1, &ca.ca_sha256, "Cold-cache local TLS");
    let call1 = tokio::spawn({
        let client = harness.client.clone();
        async move { client.sign_tls(req1).await }
    });
    let pending1 = harness.poll_pending().await?;
    assert_local_tls_pending_context(&pending1, &key1, &ca.ca_sha256, false);

    assert_eq!(
        harness
            .supply_signing(&pending1.request_id, pass, None, None)
            .await?
            .accepted,
        Some(false)
    );
    assert_eq!(
        harness
            .supply_signing(&pending1.request_id, pass, Some(pfx), Some(600))
            .await?
            .accepted,
        Some(false)
    );
    assert_eq!(
        harness
            .supply_signing(&pending1.request_id, pass, Some(pfx), None)
            .await?
            .accepted,
        Some(true)
    );

    let issued1 = call1.await??;
    assert_eq!(issued1.tier, SensitivityTier::LocalTlsCertificate);
    assert_eq!(issued1.ca_thumbprint_sha256, ca.ca_sha256);
    assert_eq!(
        fs::read_to_string(&cert1)?
            .matches("-----BEGIN CERTIFICATE-----")
            .count(),
        2
    );
    assert!(key1.is_file());
    assert_eq!(harness.adapter.calls.load(Ordering::SeqCst), 0);
    assert_eq!(harness.client.status().await?.active_remembered_grants, 0);

    // DPAPI PFX cache stores encrypted PFX only, NEVER passphrase.
    let cache_bytes = fs::read(&harness.pfx_cache_path)?;
    assert!(!cache_bytes.windows(pass.len()).any(|w| w == pass));
    assert!(
        harness
            .keystore_cache
            .get("synthetic-account", "op://Synthetic/RootCA/pfx_base64")?
            .is_some()
    );

    // Warm cache renewal: +30s extension syncs and passphrase-only succeeds with 0 desktop op calls!
    let cert2 = harness.dir.join("tls-2").join("localhost.crt");
    let key2 = harness.dir.join("tls-2").join("localhost.key");
    let req2 = local_tls_request(&cert2, &key2, &ca.ca_sha256, "Warm-cache local TLS");
    let call2 = tokio::spawn({
        let client = harness.client.clone();
        async move { client.sign_tls(req2).await }
    });
    let pending2 = harness.poll_pending().await?;
    assert_local_tls_pending_context(&pending2, &key2, &ca.ca_sha256, true);
    let extended = harness.extend(&pending2.request_id).await?;
    assert_eq!(extended.accepted, Some(true));
    assert_eq!(extended.pending.as_ref().unwrap().extension_added_secs, 30);
    assert_eq!(
        harness
            .supply_signing(&pending2.request_id, pass, None, None)
            .await?
            .accepted,
        Some(true)
    );
    let issued2 = call2.await??;
    assert_ne!(
        issued2.leaf_thumbprint_sha256,
        issued1.leaf_thumbprint_sha256
    );
    assert!(cert2.is_file() && key2.is_file());
    assert_eq!(harness.adapter.calls.load(Ordering::SeqCst), 0);

    harness.shutdown().await
}
