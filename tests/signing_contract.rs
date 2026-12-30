mod support;

use sha2::Digest;
use sha2::Sha256;
use std::env;
use std::fs;
use std::path::Path;
use std::path::PathBuf;
use std::pin::Pin;
use std::process::Command;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;
use std::time::Duration;
use support::fake_adapter::FakeAdapter;
use support::fake_approval::FakeApproval;
use support::fake_storage::FakeStorage;
use teamy_broker::broker::adapter::Adapter;
use teamy_broker::broker::engine::Engine;
use teamy_broker::broker::grants::ApprovalDuration;
use teamy_broker::broker::grants::GrantStore;
use teamy_broker::broker::preferences::MaxAppSigningGrantDurationSeconds;
use teamy_broker::broker::preferences::MaxServiceUpdateGrantDurationSeconds;
use teamy_broker::broker::preferences::PreferencesSource;
use teamy_broker::broker::preferences::UserPreferences;
use teamy_broker::broker::server::serve_at;
use teamy_broker::broker::signing::ArtifactSigner;
use teamy_broker::broker::signing::CngTlsCertificateIssuer;
use teamy_broker::broker::signing::SignedArtifactOutput;
use teamy_broker::broker::signing::SignedUpdateManifest;
use teamy_broker::broker::signing::artifact_integrity::verify_regular_file_and_hash;
use teamy_broker::broker::signing_profile::SIGNING_PROFILE_FILE_NAME;
use teamy_broker::broker::signing_profile::SigningProfile;
use teamy_broker::broker::signing_profile::SigningProfileReport;
use teamy_broker::paths::APP_HOME_ENV_VAR;
use teamy_broker::paths::AppHome;
use teamy_broker::protocol::AcquireRequest;
use teamy_broker::protocol::Backend;
use teamy_broker::protocol::FailureKind;
use teamy_broker::protocol::SensitivityTier;
use teamy_broker::protocol::SignArtifactRequest;
use teamy_broker::protocol::SignTlsRequest;
use teamy_broker::sdk::Client;
use teamy_cancellation::CancellationToken;
use tokio::task;
use uuid::Uuid;
use zeroize::Zeroizing;

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(label: &str) -> Self {
        let path = env::temp_dir().join(format!("teamy-broker-sign-{label}-{}", Uuid::new_v4()));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[derive(Debug, Default)]
struct FakeArtifactSigner {
    calls: AtomicUsize,
    fail: bool,
    seen_hashes: Mutex<Vec<String>>,
}

impl ArtifactSigner for FakeArtifactSigner {
    fn sign<'a>(
        &'a self,
        request: &'a SignArtifactRequest,
        pfx_base64: &'a [u8],
        passphrase: &'a [u8],
    ) -> Pin<Box<dyn Future<Output = eyre::Result<SignedArtifactOutput>> + Send + 'a>> {
        Box::pin(async move {
            self.calls.fetch_add(1, Ordering::SeqCst);
            eyre::ensure!(!self.fail, "synthetic signer failure");
            eyre::ensure!(
                !pfx_base64.is_empty() && !passphrase.is_empty(),
                "ephemeral signing material required"
            );
            let actual = verify_regular_file_and_hash(Path::new(&request.artifact_path))?;
            eyre::ensure!(
                actual.eq_ignore_ascii_case(&request.expected_sha256),
                "artifact SHA-256 mismatch"
            );
            self.seen_hashes.lock().unwrap().push(actual.clone());

            // Simulate Authenticode signature append changing the file digest deterministically.
            let mut bytes = fs::read(&request.artifact_path)?;
            bytes.extend_from_slice(b"::SYNTHETIC_AUTHENTICODE_SIG");
            fs::write(&request.artifact_path, &bytes)?;
            let signed_sha256 = format!("{:X}", Sha256::digest(&bytes));
            let thumbprint = match request.tier {
                SensitivityTier::PrivilegedServiceUpdate => "1".repeat(64),
                SensitivityTier::AppCodeSigning
                | SensitivityTier::LocalTlsCertificate
                | SensitivityTier::StandardSecret => "2".repeat(64),
            };
            let subject = match request.tier {
                SensitivityTier::PrivilegedServiceUpdate => {
                    "CN=Synthetic Service Update Signing, O=TeamyTest".into()
                }
                SensitivityTier::AppCodeSigning
                | SensitivityTier::LocalTlsCertificate
                | SensitivityTier::StandardSecret => "CN=Synthetic App Signing, O=TeamyTest".into(),
            };
            Ok(SignedArtifactOutput {
                signed_sha256,
                signer_thumbprint_sha256: thumbprint,
                signer_subject: subject,
            })
        })
    }
}

fn test_endpoint() -> String {
    format!(r"\\.\pipe\teamy-broker-sign-test-{}", Uuid::new_v4())
}

fn write_artifact(dir: &Path, name: &str, contents: &[u8]) -> (PathBuf, String) {
    let path = dir.join(name);
    fs::write(&path, contents).unwrap();
    let hash = verify_regular_file_and_hash(&path).unwrap();
    (path, hash)
}

fn sample_sign_request(
    artifact: &Path,
    expected_sha256: String,
    tier: SensitivityTier,
) -> SignArtifactRequest {
    SignArtifactRequest {
        account: "synthetic-account".into(),
        pfx_secret_ref: "op://Synthetic/ServiceSigning/pfx_base64".into(),
        passphrase_secret_ref: "op://Synthetic/ServiceSigning/pfx_passphrase".into(),
        tier,
        artifact_path: artifact.to_string_lossy().into_owned(),
        expected_sha256,
        target_app: "teamy-mft-daemon".into(),
        purpose: "Sign synthetic daemon build".into(),
        requesting_app: "teamy-broker-cli".into(),
        timestamp_url: None,
        apk_signing_alias: None,
        apk_expected_signer_sha256: None,
        apk_output_path: None,
    }
}

async fn start_signing_server(
    store_path: &Path,
    approval: Arc<FakeApproval>,
    preferences: UserPreferences,
) -> (
    Client,
    Arc<FakeAdapter>,
    Arc<FakeArtifactSigner>,
    task::JoinHandle<eyre::Result<()>>,
) {
    let endpoint = test_endpoint();
    let adapter = Arc::new(FakeAdapter::default());
    let signer = Arc::new(FakeArtifactSigner::default());
    let engine = Arc::new(
        Engine::new(
            Arc::<FakeAdapter>::clone(&adapter),
            approval,
            Arc::new(FakeStorage::default()),
        )
        .with_grant_store(Arc::new(
            GrantStore::at_path(store_path.to_path_buf()).unwrap(),
        ))
        .with_artifact_signer(Arc::<FakeArtifactSigner>::clone(&signer))
        .with_preferences(preferences),
    );
    let server = {
        let endpoint = endpoint.clone();
        tokio::spawn(
            async move { serve_at(engine, CancellationToken::new(), &endpoint, false).await },
        )
    };
    let client = Client::new(None)
        .unwrap()
        .with_endpoint(endpoint)
        .with_deadlines(Duration::from_secs(2), Duration::from_secs(5));
    while !client.status().await.unwrap().running {
        task::yield_now().await;
    }
    (client, adapter, signer, server)
}

#[tokio::test]
async fn tier1_once_approval_signs_without_caching_or_persisting_grant() {
    let temp = TempDirGuard::new("once");
    let store_path = temp.path().join("grants-v1.dpapi");
    let approval = Arc::new(FakeApproval {
        duration: ApprovalDuration::Once15m,
        ..Default::default()
    });
    let (client, adapter, signer, server) = start_signing_server(
        &store_path,
        Arc::clone(&approval),
        UserPreferences::default(),
    )
    .await;

    let (bin1, hash1) = write_artifact(temp.path(), "daemon-v1.exe", b"binary-v1");
    let first_request = sample_sign_request(
        &bin1,
        hash1.clone(),
        SensitivityTier::PrivilegedServiceUpdate,
    );
    let first_signed = client.sign_artifact(first_request).await.unwrap();
    assert_eq!(first_signed.tier, SensitivityTier::PrivilegedServiceUpdate);
    assert_eq!(first_signed.signer_thumbprint_sha256, "1".repeat(64));
    assert!(!first_signed.used_remembered_grant);
    assert_eq!(first_signed.grant_expires_unix_ms, None);
    assert_ne!(first_signed.signed_sha256, hash1);
    assert_eq!(approval.calls.load(Ordering::SeqCst), 1);
    assert_eq!(adapter.calls.load(Ordering::SeqCst), 2);
    assert_eq!(signer.calls.load(Ordering::SeqCst), 1);

    // Single-use signing must leave zero remembered grants and zero active leases.
    let status = client.status().await.unwrap();
    assert_eq!(status.active_leases, 0);
    assert_eq!(status.active_remembered_grants, 0);
    assert_eq!(
        client.list_remembered_grants().await.unwrap().grants.len(),
        0
    );
    // Standard secret acquisition remains unaffected by signing operations.
    let standard = client
        .acquire(support::request(Backend::Memory))
        .await
        .unwrap();
    assert_eq!(
        standard.expose(<[u8]>::len).unwrap(),
        b"SYNTHETIC_SECRET_NEVER_LOG".len()
    );
    client.purge(None).await.unwrap();

    // Second request must prompt again and re-read upstream secrets.
    let (bin2, hash2) = write_artifact(temp.path(), "daemon-v2.exe", b"binary-v2");
    let second_request =
        sample_sign_request(&bin2, hash2, SensitivityTier::PrivilegedServiceUpdate);
    let second_signed = client.sign_artifact(second_request).await.unwrap();
    assert!(!second_signed.used_remembered_grant);
    assert_eq!(second_signed.grant_expires_unix_ms, None);
    assert_eq!(approval.calls.load(Ordering::SeqCst), 3);
    assert_eq!(adapter.calls.load(Ordering::SeqCst), 5);
    assert_eq!(signer.calls.load(Ordering::SeqCst), 2);

    client.stop_force().await.unwrap();
    server.await.unwrap().unwrap();
}

#[tokio::test]
async fn tier1_ten_minute_iteration_grant_reuses_memory_blocks_acquire_exfiltration_and_revokes() {
    let temp = TempDirGuard::new("iter");
    let store_path = temp.path().join("grants-v1.dpapi");
    let approval = Arc::new(FakeApproval {
        duration: ApprovalDuration::TenMinutes,
        ..Default::default()
    });
    let (client, adapter, signer, server) = start_signing_server(
        &store_path,
        Arc::clone(&approval),
        UserPreferences::default(),
    )
    .await;

    let (bin1, hash1) = write_artifact(temp.path(), "daemon-1.exe", b"build-1");
    let first_request = sample_sign_request(&bin1, hash1, SensitivityTier::PrivilegedServiceUpdate);
    let scope_request = first_request.signing_scope_request();
    let first_signed = client.sign_artifact(first_request).await.unwrap();
    assert!(!first_signed.used_remembered_grant);
    assert!(first_signed.grant_expires_unix_ms.is_some());
    assert_eq!(approval.calls.load(Ordering::SeqCst), 1);
    assert_eq!(adapter.calls.load(Ordering::SeqCst), 2);

    // Persisted DPAPI grant store must never contain raw secret bytes.
    let raw_store = fs::read(&store_path).unwrap();
    assert!(!String::from_utf8_lossy(&raw_store).contains("SYNTHETIC_SECRET"));

    // `grants list` and `grants show` expose the Tier 1 signing scope cleanly.
    let listed = client.list_remembered_grants().await.unwrap();
    assert_eq!(listed.grants.len(), 1);
    let summary = &listed.grants[0];
    assert_eq!(
        summary.sensitivity_tier,
        Some(SensitivityTier::PrivilegedServiceUpdate)
    );
    assert_eq!(
        summary.destination,
        "sign:privileged-service-update:teamy-mft-daemon"
    );
    let detail = client
        .show_remembered_grant(summary.id.clone())
        .await
        .unwrap();
    assert_eq!(
        detail.sensitivity_tier,
        Some(SensitivityTier::PrivilegedServiceUpdate)
    );

    // Security invariant: an active signing grant must NEVER let `acquire` exfiltrate raw PFX bytes.
    let exfil_err = client.acquire(scope_request).await.unwrap_err();
    assert_eq!(
        exfil_err.downcast_ref::<FailureKind>(),
        Some(&FailureKind::RequestFailed)
    );

    // Subsequent build inside the 10-minute iteration window reuses ephemeral RAM signing material
    // without re-prompting or re-calling 1Password.
    let (bin2, hash2) = write_artifact(temp.path(), "daemon-2.exe", b"build-2");
    let second_request =
        sample_sign_request(&bin2, hash2, SensitivityTier::PrivilegedServiceUpdate);
    let second_signed = client.sign_artifact(second_request).await.unwrap();
    assert!(second_signed.used_remembered_grant);
    assert_eq!(
        second_signed.grant_expires_unix_ms,
        first_signed.grant_expires_unix_ms
    );
    assert_eq!(approval.calls.load(Ordering::SeqCst), 1);
    assert_eq!(adapter.calls.load(Ordering::SeqCst), 2);
    assert_eq!(signer.calls.load(Ordering::SeqCst), 2);

    // `purge` clears ephemeral in-memory signing material while keeping remembered consent intact.
    client.purge(None).await.unwrap();
    let (bin3, hash3) = write_artifact(temp.path(), "daemon-3.exe", b"build-3");
    let third_request = sample_sign_request(&bin3, hash3, SensitivityTier::PrivilegedServiceUpdate);
    let third_signed = client.sign_artifact(third_request).await.unwrap();
    assert!(third_signed.used_remembered_grant);
    assert_eq!(approval.calls.load(Ordering::SeqCst), 1);
    assert_eq!(adapter.calls.load(Ordering::SeqCst), 4);

    // Restart broker: remembered consent survives DPAPI reload, RAM material is wiped fail-closed.
    client.stop_force().await.unwrap();
    server.await.unwrap().unwrap();

    let restarted_approval = Arc::new(FakeApproval {
        duration: ApprovalDuration::Once15m,
        ..Default::default()
    });
    let (client2, restarted_adapter, _, server2) = start_signing_server(
        &store_path,
        Arc::clone(&restarted_approval),
        UserPreferences::default(),
    )
    .await;
    let (bin4, hash4) = write_artifact(temp.path(), "daemon-4.exe", b"build-4");
    let fourth_request =
        sample_sign_request(&bin4, hash4, SensitivityTier::PrivilegedServiceUpdate);
    let fourth_signed = client2.sign_artifact(fourth_request).await.unwrap();
    assert!(fourth_signed.used_remembered_grant);
    assert_eq!(restarted_approval.calls.load(Ordering::SeqCst), 0);
    assert_eq!(restarted_adapter.calls.load(Ordering::SeqCst), 2);

    // Revoking the grant immediately retires consent and forces re-approval on the next sign.
    let revoked = client2
        .revoke_remembered_grants(Some(summary.id.clone()))
        .await
        .unwrap();
    assert_eq!(revoked.revoked_count, 1);

    let (bin5, hash5) = write_artifact(temp.path(), "daemon-5.exe", b"build-5");
    let fifth_request = sample_sign_request(&bin5, hash5, SensitivityTier::PrivilegedServiceUpdate);
    let fifth_signed = client2.sign_artifact(fifth_request).await.unwrap();
    assert!(!fifth_signed.used_remembered_grant);
    assert_eq!(restarted_approval.calls.load(Ordering::SeqCst), 1);

    client2.stop_force().await.unwrap();
    server2.await.unwrap().unwrap();
}

#[tokio::test]
async fn server_enforces_per_tier_duration_ceilings_and_fail_closed_denials() {
    let temp = TempDirGuard::new("caps");
    let (bin, hash) = write_artifact(temp.path(), "probe.exe", b"probe-bytes");

    // 1. Tier 1 rejects durations outside [Once15m, 10m, 30m] (such as 1h or 4h).
    let store_path = temp.path().join("grants-caps-1.dpapi");
    let bad_approval = Arc::new(FakeApproval {
        duration: ApprovalDuration::OneHour,
        ..Default::default()
    });
    let (client, adapter, signer, server) =
        start_signing_server(&store_path, bad_approval, UserPreferences::default()).await;
    let err = client
        .sign_artifact(sample_sign_request(
            &bin,
            hash.clone(),
            SensitivityTier::PrivilegedServiceUpdate,
        ))
        .await
        .unwrap_err();
    assert_eq!(
        err.downcast_ref::<FailureKind>(),
        Some(&FailureKind::RequestFailed)
    );
    assert_eq!(adapter.calls.load(Ordering::SeqCst), 0);
    assert_eq!(signer.calls.load(Ordering::SeqCst), 0);
    assert_eq!(client.status().await.unwrap().active_remembered_grants, 0);
    client.stop_force().await.unwrap();
    server.await.unwrap().unwrap();

    // 2. Tier 1 respects lowered UserPreferences cap (600s blocks 30m).
    let store_path2 = temp.path().join("grants-caps-2.dpapi");
    let prefs = UserPreferences {
        max_service_update_grant_duration: MaxServiceUpdateGrantDurationSeconds::try_from(600)
            .unwrap(),
        max_app_signing_grant_duration: MaxAppSigningGrantDurationSeconds::try_from(3_600).unwrap(),
        ..UserPreferences::default()
    };
    let thirty_min_approval = Arc::new(FakeApproval {
        duration: ApprovalDuration::ThirtyMinutes,
        ..Default::default()
    });
    let (client2, adapter2, signer2, server2) =
        start_signing_server(&store_path2, thirty_min_approval, prefs).await;
    let err = client2
        .sign_artifact(sample_sign_request(
            &bin,
            hash.clone(),
            SensitivityTier::PrivilegedServiceUpdate,
        ))
        .await
        .unwrap_err();
    assert_eq!(
        err.downcast_ref::<FailureKind>(),
        Some(&FailureKind::RequestFailed)
    );
    assert_eq!(adapter2.calls.load(Ordering::SeqCst), 0);
    assert_eq!(signer2.calls.load(Ordering::SeqCst), 0);
    // Same 30m duration succeeds for Tier 2 (capped at 3600s).
    let tier2_ok = client2
        .sign_artifact(sample_sign_request(
            &bin,
            hash.clone(),
            SensitivityTier::AppCodeSigning,
        ))
        .await
        .unwrap();
    assert_eq!(tier2_ok.tier, SensitivityTier::AppCodeSigning);
    assert!(tier2_ok.grant_expires_unix_ms.is_some());
    client2.stop_force().await.unwrap();
    server2.await.unwrap().unwrap();

    // 3. Denied approval fails closed with UserDenied and invokes neither adapter nor signer.
    let (bin_denied, hash_denied) = write_artifact(temp.path(), "denied.exe", b"denied-bytes");
    let store_path3 = temp.path().join("grants-caps-3.dpapi");
    let denied_approval = Arc::new(FakeApproval {
        denied: true,
        ..Default::default()
    });
    let (client3, adapter3, signer3, server3) =
        start_signing_server(&store_path3, denied_approval, UserPreferences::default()).await;
    let denied_err = client3
        .sign_artifact(sample_sign_request(
            &bin_denied,
            hash_denied,
            SensitivityTier::PrivilegedServiceUpdate,
        ))
        .await
        .unwrap_err();
    assert_eq!(
        denied_err.downcast_ref::<FailureKind>(),
        Some(&FailureKind::UserDenied)
    );
    assert_eq!(adapter3.calls.load(Ordering::SeqCst), 0);
    assert_eq!(signer3.calls.load(Ordering::SeqCst), 0);
    client3.stop_force().await.unwrap();
    server3.await.unwrap().unwrap();
}

fn run_signing_profile_cli(home_dir: &Path, args: &[&str]) -> SigningProfileReport {
    let output = Command::new(env!("CARGO_BIN_EXE_teamy-broker"))
        .env(APP_HOME_ENV_VAR, home_dir)
        .args(["--output-format", "json", "signing-profile"])
        .args(args)
        .output()
        .expect("signing-profile CLI should run");
    assert!(
        output.status.success(),
        "stderr={}",
        String::from_utf8_lossy(&output.stderr)
    );
    facet_json::from_str(&String::from_utf8(output.stdout).unwrap()).unwrap()
}

#[tokio::test]
async fn signing_profile_cli_and_sign_command_resolve_profile_and_emit_manifest() {
    let temp = TempDirGuard::new("cli-manifest");
    let home_dir = temp.path().join("app-home");
    let home = AppHome(home_dir.clone());
    let thumbprint = "a".repeat(64);

    // 1. Configure signing-profile.json through the CLI binary in an isolated AppHome.
    let set_report = run_signing_profile_cli(
        &home_dir,
        &[
            "set",
            "--account",
            "synthetic-account",
            "--service-update-pfx-ref",
            "op://Synthetic/ServiceSigning/pfx_base64",
            "--service-update-passphrase-ref",
            "op://Synthetic/ServiceSigning/pfx_passphrase",
            "--service-update-thumbprint-sha256",
            &thumbprint,
        ],
    );
    assert_eq!(set_report.source, PreferencesSource::File);
    assert!(set_report.changed);
    assert_eq!(
        set_report.service_update_thumbprint_sha256.as_deref(),
        Some("A".repeat(64).as_str())
    );
    assert!(home.file_path(SIGNING_PROFILE_FILE_NAME).is_file());

    // 2. Verify saved profile resolves Tier 1 references and sign-artifact + manifest roundtrip.
    let loaded_profile = SigningProfile::load_optional(&home).unwrap().unwrap();
    let (pfx_ref, pass_ref) =
        loaded_profile.refs_for_tier(SensitivityTier::PrivilegedServiceUpdate);
    assert_eq!(pfx_ref, Some("op://Synthetic/ServiceSigning/pfx_base64"));
    assert_eq!(
        pass_ref,
        Some("op://Synthetic/ServiceSigning/pfx_passphrase")
    );

    let store_path = temp.path().join("grants-cli.dpapi");
    let approval = Arc::new(FakeApproval {
        duration: ApprovalDuration::Once15m,
        ..Default::default()
    });
    let (client, _adapter, _signer, server) =
        start_signing_server(&store_path, approval, UserPreferences::default()).await;

    let (artifact, pre_hash) = write_artifact(temp.path(), "teamy-mft.exe", b"service-v2-bytes");
    let signed = client
        .sign_artifact(SignArtifactRequest {
            account: loaded_profile.account.clone().unwrap(),
            pfx_secret_ref: pfx_ref.unwrap().to_owned(),
            passphrase_secret_ref: pass_ref.unwrap().to_owned(),
            tier: SensitivityTier::PrivilegedServiceUpdate,
            artifact_path: artifact.to_string_lossy().into_owned(),
            expected_sha256: pre_hash,
            target_app: "teamy-mft-daemon".into(),
            purpose: "Sign synthetic service update".into(),
            requesting_app: "teamy-broker-cli".into(),
            timestamp_url: loaded_profile.timestamp_url.clone(),
            apk_signing_alias: None,
            apk_expected_signer_sha256: None,
            apk_output_path: None,
        })
        .await
        .unwrap();
    assert_eq!(signed.tier, SensitivityTier::PrivilegedServiceUpdate);
    assert_eq!(signed.signer_thumbprint_sha256, "1".repeat(64));

    let manifest_out = temp.path().join("update-manifest.json");
    SignedUpdateManifest {
        schema_version: SignedUpdateManifest::SCHEMA_VERSION,
        target_service: "teamy-mft-daemon".into(),
        app_version: "0.2.0".into(),
        git_revision: "deadbeef1234".into(),
        build_unix_ms: 1_700_000_000_000,
        update_sequence: 42,
        exe_sha256: signed.signed_sha256.clone(),
    }
    .save_to_path(&manifest_out)
    .unwrap();

    let manifest: SignedUpdateManifest =
        facet_json::from_str(&fs::read_to_string(&manifest_out).unwrap()).unwrap();
    assert_eq!(manifest.schema_version, 1);
    assert_eq!(manifest.target_service, "teamy-mft-daemon");
    assert_eq!(manifest.update_sequence, 42);
    assert_eq!(manifest.exe_sha256, signed.signed_sha256);

    // 3. `signing-profile show` and `clear` operate cleanly through the CLI binary.
    let shown = run_signing_profile_cli(&home_dir, &["show"]);
    assert_eq!(shown.source, PreferencesSource::File);
    assert_eq!(shown.account.as_deref(), Some("synthetic-account"));

    let cleared = run_signing_profile_cli(&home_dir, &["clear"]);
    assert_eq!(cleared.source, PreferencesSource::Default);
    assert!(cleared.changed);
    assert!(!home.file_path(SIGNING_PROFILE_FILE_NAME).exists());

    client.stop_force().await.unwrap();
    server.await.unwrap().unwrap();
}

#[tokio::test]
async fn broker_mediated_apk_signing_uses_tier2_grants_and_blocks_keystore_exfiltration() {
    let temp = TempDirGuard::new("apk");
    let home_dir = temp.path().join("app-home");
    let cert_sha = "c".repeat(64);
    let set_report = run_signing_profile_cli(
        &home_dir,
        &[
            "set",
            "--account",
            "synthetic-account",
            "--android-signing-keystore-ref",
            "op://Synthetic/AndroidSigning/keystore_base64",
            "--android-signing-passphrase-ref",
            "op://Synthetic/AndroidSigning/keystore_passphrase",
            "--android-signing-alias",
            "teamy-broker-release",
            "--android-signing-cert-sha256",
            &cert_sha,
            "--android-sdk-root",
            r"C:\Tools\Android\Sdk",
            "--java-bin",
            r"C:\Tools\Jdk\bin",
        ],
    );
    assert_eq!(
        set_report.android_signing_alias.as_deref(),
        Some("teamy-broker-release")
    );
    assert_eq!(
        set_report.android_signing_cert_sha256.as_deref(),
        Some("C".repeat(64).as_str())
    );

    let store_path = temp.path().join("grants-apk.dpapi");
    let approval = Arc::new(FakeApproval {
        duration: ApprovalDuration::ThirtyMinutes,
        ..Default::default()
    });
    let (client, adapter, signer, server) = start_signing_server(
        &store_path,
        Arc::clone(&approval),
        UserPreferences::default(),
    )
    .await;

    let (apk1, hash1) = write_artifact(temp.path(), "aligned-1.apk", b"unsigned-apk-v1");
    let req1 = SignArtifactRequest {
        account: "synthetic-account".into(),
        pfx_secret_ref: "op://Synthetic/AndroidSigning/keystore_base64".into(),
        passphrase_secret_ref: "op://Synthetic/AndroidSigning/keystore_passphrase".into(),
        tier: SensitivityTier::AppCodeSigning,
        artifact_path: apk1.to_string_lossy().into_owned(),
        expected_sha256: hash1,
        target_app: "teamy-broker-android".into(),
        purpose: "Sign Android release APK".into(),
        requesting_app: "teamy-broker-android-release".into(),
        timestamp_url: None,
        apk_signing_alias: Some("teamy-broker-release".into()),
        apk_expected_signer_sha256: Some("C".repeat(64)),
        apk_output_path: Some(temp.path().join("out-1.apk").to_string_lossy().into_owned()),
    };
    let scope = req1.signing_scope_request();
    let signed1 = client.sign_artifact(req1).await.unwrap();
    assert_eq!(signed1.tier, SensitivityTier::AppCodeSigning);
    assert!(!signed1.used_remembered_grant);
    assert!(signed1.grant_expires_unix_ms.is_some());
    assert_eq!(approval.calls.load(Ordering::SeqCst), 1);
    assert_eq!(adapter.calls.load(Ordering::SeqCst), 2);
    assert_eq!(signer.calls.load(Ordering::SeqCst), 1);

    // Raw keystore bytes cannot be exfiltrated via `acquire` even with an active signing grant.
    let exfil = client.acquire(scope).await.unwrap_err();
    assert_eq!(
        exfil.downcast_ref::<FailureKind>(),
        Some(&FailureKind::RequestFailed)
    );

    // Second APK build reuses the remembered Tier 2 signing grant without re-prompting or re-calling 1Password.
    let (apk2, hash2) = write_artifact(temp.path(), "aligned-2.apk", b"unsigned-apk-v2");
    let req2 = SignArtifactRequest {
        account: "synthetic-account".into(),
        pfx_secret_ref: "op://Synthetic/AndroidSigning/keystore_base64".into(),
        passphrase_secret_ref: "op://Synthetic/AndroidSigning/keystore_passphrase".into(),
        tier: SensitivityTier::AppCodeSigning,
        artifact_path: apk2.to_string_lossy().into_owned(),
        expected_sha256: hash2,
        target_app: "teamy-broker-android".into(),
        purpose: "Sign Android release APK".into(),
        requesting_app: "teamy-broker-android-release".into(),
        timestamp_url: None,
        apk_signing_alias: Some("teamy-broker-release".into()),
        apk_expected_signer_sha256: Some("C".repeat(64)),
        apk_output_path: Some(temp.path().join("out-2.apk").to_string_lossy().into_owned()),
    };
    let signed2 = client.sign_artifact(req2).await.unwrap();
    assert!(signed2.used_remembered_grant);
    assert_eq!(approval.calls.load(Ordering::SeqCst), 1);
    assert_eq!(adapter.calls.load(Ordering::SeqCst), 2);
    assert_eq!(signer.calls.load(Ordering::SeqCst), 2);

    client.stop_force().await.unwrap();
    server.await.unwrap().unwrap();
}

#[derive(Debug)]
struct KeyedSecretAdapter {
    calls: AtomicUsize,
    pfx_ref: String,
    pfx_b64: Vec<u8>,
    pass_ref: String,
    passphrase: Vec<u8>,
}

impl Adapter for KeyedSecretAdapter {
    fn read<'a>(
        &'a self,
        request: &'a AcquireRequest,
    ) -> Pin<Box<dyn Future<Output = eyre::Result<Zeroizing<Vec<u8>>>> + Send + 'a>> {
        Box::pin(async move {
            self.calls.fetch_add(1, Ordering::SeqCst);
            if request.secret_ref == self.pfx_ref {
                Ok(Zeroizing::new(self.pfx_b64.clone()))
            } else if request.secret_ref == self.pass_ref {
                Ok(Zeroizing::new(self.passphrase.clone()))
            } else {
                Err(eyre::eyre!("unexpected synthetic secret ref"))
            }
        })
    }
}

fn generate_dotnet_ecdsa_p384_root_ca_pfx(passphrase: &str) -> (String, String) {
    let script = format!(
        concat!(
            "$ErrorActionPreference='Stop';",
            "$ec=[System.Security.Cryptography.ECDsa]::Create([System.Security.Cryptography.ECCurve+NamedCurves]::nistP384);",
            "$req=[System.Security.Cryptography.X509Certificates.CertificateRequest]::new(",
            "'CN=Teamy Synthetic DotNet P384 Root CA, O=TeamyTest',",
            "$ec,",
            "[System.Security.Cryptography.HashAlgorithmName]::SHA384);",
            "$req.CertificateExtensions.Add([System.Security.Cryptography.X509Certificates.X509BasicConstraintsExtension]::new($true,$false,0,$true));",
            "$req.CertificateExtensions.Add([System.Security.Cryptography.X509Certificates.X509KeyUsageExtension]::new([System.Security.Cryptography.X509Certificates.X509KeyUsageFlags]::KeyCertSign -bor [System.Security.Cryptography.X509Certificates.X509KeyUsageFlags]::CrlSign,$true));",
            "$now=[DateTimeOffset]::UtcNow;",
            "$cert=$req.CreateSelfSigned($now.AddMinutes(-5),$now.AddDays(30));",
            "$pfx=$cert.Export([System.Security.Cryptography.X509Certificates.X509ContentType]::Pfx,'{passphrase}');",
            "$sha=[Convert]::ToHexString([System.Security.Cryptography.SHA256]::HashData($cert.RawData));",
            "[Console]::Out.WriteLine($sha);",
            "[Console]::Out.WriteLine([Convert]::ToBase64String($pfx));",
        ),
        passphrase = passphrase,
    );
    let output = Command::new("pwsh")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .output()
        .expect("pwsh must be available to export synthetic .NET ECDSA P-384 PFX");
    assert!(
        output.status.success(),
        "synthetic .NET P-384 PFX export failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    let mut lines = stdout.lines().filter(|l| !l.trim().is_empty());
    let sha = lines.next().expect("CA SHA-256 line").trim().to_owned();
    let pfx_b64 = lines.next().expect("PFX base64 line").trim().to_owned();
    assert_eq!(sha.len(), 64);
    assert_ne!(pfx_b64, "");
    (sha, pfx_b64)
}

async fn assert_sign_tls_rejected_without_adapter_read(
    temp_dir: &Path,
    approval: FakeApproval,
    req: SignTlsRequest,
    expected_kind: FailureKind,
) {
    let adapter_guard = Arc::new(KeyedSecretAdapter {
        calls: AtomicUsize::new(0),
        pfx_ref: "op://Synthetic/RootCA/pfx_base64".into(),
        pfx_b64: Vec::new(),
        pass_ref: "op://Synthetic/RootCA/pfx_passphrase".into(),
        passphrase: Vec::new(),
    });
    let ep = test_endpoint();
    let eng = Arc::new(
        Engine::new(
            Arc::<KeyedSecretAdapter>::clone(&adapter_guard),
            Arc::new(approval),
            Arc::new(FakeStorage::default()),
        )
        .with_grant_store(Arc::new(
            GrantStore::at_path(temp_dir.join(format!("grants-{}.dpapi", Uuid::new_v4()))).unwrap(),
        ))
        .with_tls_issuer(Arc::new(CngTlsCertificateIssuer)),
    );
    let srv = {
        let ep = ep.clone();
        tokio::spawn(async move { serve_at(eng, CancellationToken::new(), &ep, false).await })
    };
    let cli = Client::new(None)
        .unwrap()
        .with_endpoint(ep)
        .with_deadlines(Duration::from_secs(2), Duration::from_secs(5));
    while !cli.status().await.unwrap().running {
        task::yield_now().await;
    }
    let err = cli.sign_tls(req).await.unwrap_err();
    assert_eq!(err.downcast_ref::<FailureKind>(), Some(&expected_kind));
    assert_eq!(adapter_guard.calls.load(Ordering::SeqCst), 0);
    cli.stop_force().await.unwrap();
    srv.await.unwrap().unwrap();
}

#[test]
fn signing_profile_cli_roundtrips_root_ca_references() {
    let temp = TempDirGuard::new("tls-profile");
    let home_dir = temp.path().join("app-home");
    let ca_sha256 = "D".repeat(64);
    let set_report = run_signing_profile_cli(
        &home_dir,
        &[
            "set",
            "--account",
            "synthetic-account",
            "--root-ca-pfx-ref",
            "op://Synthetic/RootCA/pfx_base64",
            "--root-ca-passphrase-ref",
            "op://Synthetic/RootCA/pfx_passphrase",
            "--root-ca-thumbprint-sha256",
            &ca_sha256.to_ascii_lowercase(),
            "--root-ca-label",
            "Teamy Synthetic Root CA",
        ],
    );
    assert_eq!(
        set_report.root_ca_pfx_ref.as_deref(),
        Some("op://Synthetic/RootCA/pfx_base64")
    );
    assert_eq!(
        set_report.root_ca_passphrase_ref.as_deref(),
        Some("op://Synthetic/RootCA/pfx_passphrase")
    );
    assert_eq!(
        set_report.root_ca_thumbprint_sha256.as_deref(),
        Some(ca_sha256.as_str())
    );
    assert_eq!(
        set_report.root_ca_label.as_deref(),
        Some("Teamy Synthetic Root CA")
    );
    let shown = run_signing_profile_cli(&home_dir, &["show"]);
    assert_eq!(
        shown.root_ca_thumbprint_sha256.as_deref(),
        Some(ca_sha256.as_str())
    );
    let cleared = run_signing_profile_cli(&home_dir, &["clear"]);
    assert_eq!(cleared.source, PreferencesSource::Default);
    assert_eq!(cleared.root_ca_pfx_ref, None);
}

async fn start_tls_signing_server(
    store_path: PathBuf,
    adapter: Arc<KeyedSecretAdapter>,
    approval: Arc<FakeApproval>,
) -> (Client, task::JoinHandle<eyre::Result<()>>) {
    let endpoint = test_endpoint();
    let engine = Arc::new(
        Engine::new(adapter, approval, Arc::new(FakeStorage::default()))
            .with_grant_store(Arc::new(GrantStore::at_path(store_path).unwrap()))
            .with_tls_issuer(Arc::new(CngTlsCertificateIssuer)),
    );
    let server = {
        let endpoint = endpoint.clone();
        tokio::spawn(
            async move { serve_at(engine, CancellationToken::new(), &endpoint, false).await },
        )
    };
    let client = Client::new(None)
        .unwrap()
        .with_endpoint(endpoint)
        .with_deadlines(Duration::from_secs(2), Duration::from_secs(10));
    while !client.status().await.unwrap().running {
        task::yield_now().await;
    }
    (client, server)
}

fn sample_tls_request(
    cert_out: &Path,
    key_out: &Path,
    expected_ca_sha256: String,
) -> SignTlsRequest {
    SignTlsRequest {
        account: "synthetic-account".into(),
        ca_pfx_secret_ref: "op://Synthetic/RootCA/pfx_base64".into(),
        ca_passphrase_secret_ref: "op://Synthetic/RootCA/pfx_passphrase".into(),
        expected_ca_sha256: Some(expected_ca_sha256),
        cert_out_path: cert_out.to_string_lossy().into_owned(),
        key_out_path: key_out.to_string_lossy().into_owned(),
        common_name: "localhost".into(),
        dns_names: vec!["localhost".into()],
        ip_addresses: vec!["127.0.0.1".into(), "::1".into()],
        validity_days: 395,
        target_app: "teamy-downloader".into(),
        purpose: "Issue localhost TLS certificate from .NET P-384 Root CA".into(),
        requesting_app: "teamy-broker-cli".into(),
    }
}

#[tokio::test]
async fn sign_tls_end_to_end_with_dotnet_ecdsa_p384_pfx_and_fail_closed_guards() {
    let temp = TempDirGuard::new("tls-e2e");
    let passphrase = "synthetic-dotnet-p384-pw";
    let (ca_sha256, ca_pfx_b64) = generate_dotnet_ecdsa_p384_root_ca_pfx(passphrase);

    let adapter = Arc::new(KeyedSecretAdapter {
        calls: AtomicUsize::new(0),
        pfx_ref: "op://Synthetic/RootCA/pfx_base64".into(),
        pfx_b64: ca_pfx_b64.into_bytes(),
        pass_ref: "op://Synthetic/RootCA/pfx_passphrase".into(),
        passphrase: passphrase.as_bytes().to_vec(),
    });
    let approval = Arc::new(FakeApproval {
        duration: ApprovalDuration::Once15m,
        ..Default::default()
    });
    let (client, server) = start_tls_signing_server(
        temp.path().join("grants-tls.dpapi"),
        Arc::clone(&adapter),
        Arc::clone(&approval),
    )
    .await;

    let cert_out = temp.path().join("certs").join("localhost.crt");
    let key_out = temp.path().join("certs").join("localhost.key");
    let req = sample_tls_request(&cert_out, &key_out, ca_sha256.clone());
    let scope = req.signing_scope_request();

    let issued = client.sign_tls(req.clone()).await.unwrap();
    assert_eq!(issued.tier, SensitivityTier::LocalTlsCertificate);
    assert_eq!(issued.ca_thumbprint_sha256, ca_sha256);
    assert_eq!(issued.subject, "CN=localhost, O=TeamDman");
    assert_eq!(issued.sans, vec!["DNS:localhost", "IP:127.0.0.1", "IP:::1"]);
    assert_eq!(approval.calls.load(Ordering::SeqCst), 1);
    assert_eq!(adapter.calls.load(Ordering::SeqCst), 2);
    assert_eq!(client.status().await.unwrap().active_remembered_grants, 0);

    let chain_pem = fs::read_to_string(&cert_out).unwrap();
    assert_eq!(chain_pem.matches("-----BEGIN CERTIFICATE-----").count(), 2);
    let key_pem = fs::read_to_string(&key_out).unwrap();
    assert!(key_pem.contains(&format!("{}{}", "-----BEGIN ", "PRIVATE KEY-----")));

    assert_eq!(
        client
            .acquire(scope)
            .await
            .unwrap_err()
            .downcast_ref::<FailureKind>(),
        Some(&FailureKind::RequestFailed)
    );
    let issued2 = client.sign_tls(req.clone()).await.unwrap();
    assert_ne!(
        issued2.leaf_thumbprint_sha256,
        issued.leaf_thumbprint_sha256
    );
    assert_eq!(approval.calls.load(Ordering::SeqCst), 2);

    let bad_cert = temp.path().join("bad").join("localhost.crt");
    let bad_key = temp.path().join("bad").join("localhost.key");
    let bad_pin_req = SignTlsRequest {
        expected_ca_sha256: Some("0".repeat(64)),
        cert_out_path: bad_cert.to_string_lossy().into_owned(),
        key_out_path: bad_key.to_string_lossy().into_owned(),
        ..req.clone()
    };
    assert_eq!(
        client
            .sign_tls(bad_pin_req)
            .await
            .unwrap_err()
            .downcast_ref::<FailureKind>(),
        Some(&FailureKind::RequestFailed)
    );
    assert!(!bad_cert.exists() && !bad_key.exists());

    client.stop_force().await.unwrap();
    server.await.unwrap().unwrap();

    assert_sign_tls_rejected_without_adapter_read(
        temp.path(),
        FakeApproval {
            duration: ApprovalDuration::TenMinutes,
            ..Default::default()
        },
        req.clone(),
        FailureKind::RequestFailed,
    )
    .await;
    assert_sign_tls_rejected_without_adapter_read(
        temp.path(),
        FakeApproval {
            denied: true,
            ..Default::default()
        },
        req,
        FailureKind::UserDenied,
    )
    .await;
}
