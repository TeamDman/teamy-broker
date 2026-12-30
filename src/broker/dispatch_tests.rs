use super::app_request::AppRequest;
use super::app_result::AppResult;
use super::dispatch::invoke_with_client;
use super::grants::GrantRevokeScope;
use super::phone_authorization_mode::PhoneAuthorizationMode;
use super::phone_authorization_request::PhoneAuthorizationRequest;
use super::purge_scope::PurgeScope;
use super::synthetic_credential_fixture;
use crate::cli::Command;
use crate::cli::output::CliOutput;
use crate::cli::output::OutputFormat;
use crate::cli::phone::PhoneArgs;
use crate::cli::phone::PhoneCommand;
use crate::cli::phone::confirm::PhoneConfirmArgs;
use crate::cli::sign_tls::SignTlsArgs;
use crate::platform::pipe_security;
use crate::protocol::CAPABILITIES;
use crate::protocol::FailureKind;
use crate::protocol::Hello;
use crate::protocol::PHONE_COSIGN_CAPABILITY;
use crate::protocol::PhoneCosignManifestResult;
use crate::protocol::PhoneCosignerInfo;
use crate::protocol::PhoneStatus;
use crate::protocol::REMEMBERED_GRANTS_CAPABILITY;
use crate::protocol::RememberedGrantRevokeResult;
use crate::protocol::Request;
use crate::protocol::Response;
use crate::protocol::SIGN_ARTIFACT_CAPABILITY;
use crate::protocol::SIGN_TLS_CAPABILITY;
use crate::protocol::SensitivityTier;
use crate::protocol::SignArtifactRequest;
use crate::protocol::SignArtifactResult;
use crate::protocol::SignTlsRequest;
use crate::protocol::SignTlsResult;
use crate::protocol::SignedUpdateManifest;
use crate::protocol::VERSION;
use crate::protocol::pairing_comparison::PairingCode;
use crate::protocol::pairing_comparison::PairingConfirmationResult;
use crate::protocol::phone_status::PhoneConnectionState;
use crate::protocol::phone_status::PhoneDiagnostic;
use crate::protocol::phone_status::PhoneRuntimeState;
use crate::protocol::wire;
use crate::sdk::Client;
use std::path::Path;
use std::time::Duration;
use teamy_cancellation::CancellationToken;
use tokio::io::AsyncReadExt;
use tokio::net::windows::named_pipe::NamedPipeServer;
use tokio::sync::oneshot;
use tokio::time;
use uuid::Uuid;

fn endpoint() -> (NamedPipeServer, Client) {
    let endpoint = format!(r"\\.\pipe\teamy-dispatch-test-{}", Uuid::new_v4());
    let pipe = pipe_security::create(&endpoint, true).unwrap();
    let client = Client::new(None).unwrap().with_endpoint(endpoint);
    (pipe, client)
}

async fn receive(pipe: &mut NamedPipeServer) -> Request {
    pipe.connect().await.unwrap();
    wire::write(
        pipe,
        &Hello {
            version: VERSION,
            instance_id: Uuid::new_v4().to_string(),
            capabilities: CAPABILITIES
                .iter()
                .copied()
                .chain([
                    "shutdown-state-v1",
                    "persistent-no-vault-phone-v1",
                    REMEMBERED_GRANTS_CAPABILITY,
                    SIGN_ARTIFACT_CAPABILITY,
                    SIGN_TLS_CAPABILITY,
                    PHONE_COSIGN_CAPABILITY,
                ])
                .map(Into::into)
                .collect(),
        },
    )
    .await
    .unwrap();
    let _: Hello = wire::read(pipe).await.unwrap();
    let request: Request = wire::read(pipe).await.unwrap();
    request.validate().unwrap();
    request
}

fn phone_status() -> PhoneStatus {
    PhoneStatus {
        paired: false,
        pairing_window_open: false,
        pairing_attempt_id: None,
        listener: false,
        connection: PhoneConnectionState::Disconnected,
        runtime: PhoneRuntimeState::Stopped,
        diagnostic: PhoneDiagnostic::default(),
        scope: "synthetic".into(),
        peer: "synthetic".into(),
        pairing_runtime_available: Some(true),
    }
}

#[tokio::test]
async fn read_only_control_cancellation_closes_the_owned_exchange_promptly() {
    let id = Uuid::new_v4().to_string();
    for (request, operation) in [
        (AppRequest::Status, "status"),
        (AppRequest::GrantsList, "grants-list"),
        (
            AppRequest::GrantsShow(id.clone().try_into().unwrap()),
            "grants-show",
        ),
        (AppRequest::PhoneStatus, "phone-status"),
        (AppRequest::PhoneList, "phone-list"),
        (
            AppRequest::PairingInspect(id.clone().try_into().unwrap()),
            "phone-pair-inspect",
        ),
    ] {
        let (mut pipe, client) = endpoint();
        let (seen, received) = oneshot::channel();
        let server = tokio::spawn(async move {
            assert_eq!(receive(&mut pipe).await.operation, operation);
            seen.send(()).unwrap();
            let mut byte = [0];
            assert_eq!(
                time::timeout(Duration::from_secs(1), pipe.read(&mut byte))
                    .await
                    .unwrap()
                    .unwrap(),
                0
            );
        });
        let cancellation = CancellationToken::new();
        let token = cancellation.clone();
        let pending = tokio::spawn(invoke_with_client(request, token, Some(client)));
        time::timeout(Duration::from_secs(2), received)
            .await
            .unwrap()
            .unwrap();
        cancellation.request_cancel("synthetic read cancellation");
        let result = time::timeout(Duration::from_secs(1), pending)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            result.unwrap_err().downcast_ref::<FailureKind>(),
            Some(&FailureKind::RequestCancelled)
        );
        server.await.unwrap();
    }
}

#[tokio::test]
async fn confirmed_mutation_is_rendered_when_cancellation_races_its_response() {
    // Uppercase remains byte-for-byte identical at the wire boundary.
    let id = Uuid::new_v4().to_string().to_uppercase();
    let command = Command::Phone(PhoneArgs {
        command: PhoneCommand::Confirm(PhoneConfirmArgs {
            attempt_id: id.clone(),
            comparison_stdin: true,
        }),
    });
    let policy = command.completion_policy();
    let request = command
        .into_request_with_comparison(Some(PairingCode {
            comparison: "synthetic-comparison".into(),
        }))
        .unwrap();
    let (mut pipe, client) = endpoint();
    let (seen, received) = oneshot::channel();
    let (reply, released) = oneshot::channel();
    let wire_id = id.clone();
    let server = tokio::spawn(async move {
        let request = receive(&mut pipe).await;
        assert_eq!(request.operation, "phone-pair-confirm");
        assert_eq!(request.lease_id.as_deref(), Some(wire_id.as_str()));
        let code: PairingCode = wire::read(&mut pipe).await.unwrap();
        assert_eq!(code.comparison, "synthetic-comparison");
        seen.send(()).unwrap();
        released.await.unwrap();
        wire::write(&mut pipe, &Response::code("pairing-confirmation"))
            .await
            .unwrap();
        wire::write(
            &mut pipe,
            &PairingConfirmationResult {
                attempt_id: wire_id,
                accepted: true,
            },
        )
        .await
        .unwrap();
    });
    let cancellation = CancellationToken::new();
    let mut pending = tokio::spawn(invoke_with_client(
        request,
        cancellation.clone(),
        Some(client),
    ));
    time::timeout(Duration::from_secs(2), received)
        .await
        .unwrap()
        .unwrap();
    cancellation.request_cancel("synthetic mutation cancellation");
    let premature = time::timeout(Duration::from_millis(100), &mut pending).await;
    reply.send(()).unwrap();
    let result = match premature {
        Ok(result) => {
            let _ = server.await;
            panic!("mutation completed before the resident response: {result:?}");
        }
        Err(_elapsed) => pending.await.unwrap().unwrap(),
    };
    server.await.unwrap();
    let mut bytes = Vec::new();
    CliOutput::from_app_result(result, None)
        .emit_completed_to(
            &mut bytes,
            Some(OutputFormat::Json),
            false,
            &cancellation,
            policy,
        )
        .unwrap();
    let encoded = String::from_utf8(bytes).unwrap();
    let report: PairingConfirmationResult = facet_json::from_str(&encoded).unwrap();
    assert!(report.accepted);
    assert_eq!(report.attempt_id, id);
}

#[tokio::test]
async fn cancelled_before_start_does_not_send_a_mutation() {
    let (pipe, client) = endpoint();
    let cancellation = CancellationToken::new();
    cancellation.request_cancel("synthetic pre-start cancellation");
    let result = invoke_with_client(AppRequest::PhoneRevoke, cancellation, Some(client)).await;
    assert_eq!(
        result.unwrap_err().to_string(),
        "synthetic pre-start cancellation"
    );
    let _ = time::timeout(Duration::from_millis(30), pipe.connect())
        .await
        .expect_err("pre-start cancellation must leave the pipe unconnected");
}

#[tokio::test]
async fn failed_mutation_response_is_not_promoted_to_success_after_cancellation() {
    let (mut pipe, client) = endpoint();
    let cancellation = CancellationToken::new();
    let trigger = cancellation.clone();
    let server = tokio::spawn(async move {
        assert_eq!(receive(&mut pipe).await.operation, "phone-revoke");
        trigger.request_cancel("synthetic cancellation after send");
        wire::write(&mut pipe, &Response::code("failed"))
            .await
            .unwrap();
    });
    let result = invoke_with_client(AppRequest::PhoneRevoke, cancellation, Some(client)).await;
    assert_eq!(
        result.unwrap_err().to_string(),
        "phone control rejected; inspect status and revoke before replacing"
    );
    server.await.unwrap();
}

#[tokio::test]
async fn phone_pair_maps_missing_pairing_runtime_reply_to_actionable_error() {
    use crate::broker::phone::config::phone_config_error::PhoneConfigError;

    let (mut pipe, client) = endpoint();
    let server = tokio::spawn(async move {
        assert_eq!(receive(&mut pipe).await.operation, "phone-pair");
        wire::write(&mut pipe, &Response::code("phone-pairing-runtime-missing"))
            .await
            .unwrap();
    });
    let err = invoke_with_client(
        AppRequest::PhonePair,
        CancellationToken::new(),
        Some(client),
    )
    .await
    .unwrap_err();
    assert_eq!(
        err.downcast_ref::<PhoneConfigError>(),
        Some(&PhoneConfigError::PairingRuntimeUnavailable)
    );
    server.await.unwrap();
}

#[tokio::test]
async fn typed_control_requests_preserve_existing_wire_operations_and_scopes() {
    let id = Uuid::new_v4().to_string().to_uppercase();
    let mut cases = vec![
        (AppRequest::Purge(PurgeScope::All), "purge", None),
        (
            AppRequest::Purge(PurgeScope::Lease(id.clone().try_into().unwrap())),
            "purge",
            Some(id.clone()),
        ),
        (AppRequest::StopWhenIdle, "stop", None),
        (AppRequest::StopForce, "stop-force", None),
        (AppRequest::PhonePair, "phone-pair", None),
        (AppRequest::PhoneRevoke, "phone-revoke", None),
        (
            AppRequest::PairingCancel(id.clone().try_into().unwrap()),
            "phone-pair-cancel",
            Some(id),
        ),
    ];
    for (mode, operation) in [
        (
            PhoneAuthorizationMode::DesktopOnly,
            "phone-authorize-desktop",
        ),
        (
            PhoneAuthorizationMode::AllowSupply,
            "phone-authorize-supply",
        ),
        (
            PhoneAuthorizationMode::SyntheticFixture,
            "phone-authorize-fixture",
        ),
    ] {
        cases.push((
            AppRequest::PhoneAuthorize(
                PhoneAuthorizationRequest::new(synthetic_credential_fixture::request(), mode)
                    .unwrap(),
            ),
            operation,
            None,
        ));
    }
    for (request, operation, expected_id) in cases {
        let (mut pipe, client) = endpoint();
        let server = tokio::spawn(async move {
            let request = receive(&mut pipe).await;
            assert_eq!(request.operation, operation);
            assert_eq!(request.lease_id, expected_id);
            if operation.starts_with("phone-authorize-") {
                assert_eq!(
                    request.acquire,
                    Some(synthetic_credential_fixture::request())
                );
            } else {
                assert!(request.acquire.is_none());
            }
            if operation == "phone-pair-cancel" {
                wire::write(&mut pipe, &Response::code("pairing-confirmation"))
                    .await
                    .unwrap();
                wire::write(
                    &mut pipe,
                    &PairingConfirmationResult {
                        attempt_id: expected_id.unwrap(),
                        accepted: true,
                    },
                )
                .await
                .unwrap();
            } else if operation.starts_with("phone-") {
                wire::write(&mut pipe, &Response::code("phone-status"))
                    .await
                    .unwrap();
                wire::write(&mut pipe, &phone_status()).await.unwrap();
            } else {
                wire::write(&mut pipe, &Response::code("ok")).await.unwrap();
            }
        });
        let result = time::timeout(
            Duration::from_secs(2),
            invoke_with_client(request, CancellationToken::new(), Some(client)),
        )
        .await
        .unwrap()
        .unwrap();
        assert!(matches!(
            result,
            AppResult::Completed
                | AppResult::PhoneStatus(_)
                | AppResult::PhonePair(_)
                | AppResult::PairingConfirmation(_)
        ));
        server.await.unwrap();
    }
}

#[tokio::test]
async fn grants_revoke_dispatch_preserves_wire_operation_and_scope() {
    let id = Uuid::new_v4().to_string().to_uppercase();
    for (scope, expected_id) in [
        (GrantRevokeScope::All, None),
        (
            GrantRevokeScope::Grant(id.clone().try_into().unwrap()),
            Some(id),
        ),
    ] {
        let (mut pipe, client) = endpoint();
        let server = tokio::spawn(async move {
            let request = receive(&mut pipe).await;
            assert_eq!(request.operation, "grants-revoke");
            assert_eq!(request.lease_id, expected_id);
            assert!(request.acquire.is_none());
            wire::write(&mut pipe, &Response::code("grants-revoke"))
                .await
                .unwrap();
            wire::write(&mut pipe, &RememberedGrantRevokeResult { revoked_count: 1 })
                .await
                .unwrap();
        });
        let result = time::timeout(
            Duration::from_secs(2),
            invoke_with_client(
                AppRequest::GrantsRevoke(scope),
                CancellationToken::new(),
                Some(client),
            ),
        )
        .await
        .unwrap()
        .unwrap();
        assert!(matches!(result, AppResult::RememberedGrantsRevoked(_)));
        server.await.unwrap();
    }
}

async fn run_mock_sign_server(
    mut pipe: NamedPipeServer,
    expected_pre_hash: String,
    signed_hash: String,
) {
    let header = receive(&mut pipe).await;
    assert_eq!(header.operation, "sign-artifact");
    assert!(header.acquire.is_none());
    assert!(header.lease_id.is_none());
    let payload: SignArtifactRequest = wire::read(&mut pipe).await.unwrap();
    assert_eq!(payload.account, "synthetic-account");
    assert_eq!(
        payload.pfx_secret_ref,
        "op://Synthetic/ServiceSigning/pfx_base64"
    );
    assert_eq!(
        payload.passphrase_secret_ref,
        "op://Synthetic/ServiceSigning/pfx_passphrase"
    );
    assert_eq!(payload.tier, SensitivityTier::PrivilegedServiceUpdate);
    assert_eq!(payload.expected_sha256, expected_pre_hash);
    assert_eq!(
        payload.timestamp_url.as_deref(),
        Some("https://timestamp.example.invalid/rfc3161")
    );
    wire::write(&mut pipe, &Response::code("signed"))
        .await
        .unwrap();
    wire::write(
        &mut pipe,
        &SignArtifactResult {
            signed_sha256: signed_hash,
            signer_thumbprint_sha256: "D".repeat(64),
            signer_subject: "CN=Synthetic Service Signer".into(),
            tier: SensitivityTier::PrivilegedServiceUpdate,
            used_remembered_grant: false,
            grant_expires_unix_ms: None,
        },
    )
    .await
    .unwrap();
}

#[tokio::test]
async fn sign_command_dispatch_resolves_profile_sends_sign_artifact_and_writes_manifest() {
    use super::signing::SignedUpdateManifest;
    use super::signing::artifact_integrity::verify_regular_file_and_hash;
    use super::signing_profile::SigningProfile;
    use crate::cli::sign::SignArgs;
    use crate::cli::sign::SignTierArg;
    use crate::paths::AppHome;
    use std::env;
    use std::fs;

    let temp_dir = env::temp_dir().join(format!("teamy-dispatch-sign-{}", Uuid::new_v4()));
    fs::create_dir_all(&temp_dir).unwrap();
    let home = AppHome(temp_dir.join("home"));
    SigningProfile {
        account: Some("synthetic-account".into()),
        service_update_pfx_ref: Some("op://Synthetic/ServiceSigning/pfx_base64".into()),
        service_update_passphrase_ref: Some("op://Synthetic/ServiceSigning/pfx_passphrase".into()),
        timestamp_url: Some("https://timestamp.example.invalid/rfc3161".into()),
        ..SigningProfile::default()
    }
    .save(&home)
    .unwrap();

    let artifact = temp_dir.join("candidate.exe");
    fs::write(&artifact, b"synthetic candidate exe").unwrap();
    let expected_pre_hash = verify_regular_file_and_hash(&artifact).unwrap();
    let manifest_out = temp_dir.join("update-manifest.json");
    let expected_signed_hash = "C".repeat(64);

    let (pipe, client) = endpoint();
    let server = tokio::spawn(run_mock_sign_server(
        pipe,
        expected_pre_hash,
        expected_signed_hash.clone(),
    ));

    let args = SignArgs {
        artifact_path: artifact.to_string_lossy().into_owned(),
        tier: SignTierArg::PrivilegedServiceUpdate,
        target_app: "teamy-mft-daemon".into(),
        purpose: "Sign synthetic update".into(),
        requesting_app: None,
        account: None,
        pfx_ref: None,
        passphrase_ref: None,
        timestamp_url: None,
        app_home: Some(home.0.to_string_lossy().into_owned()),
        manifest_out: Some(manifest_out.to_string_lossy().into_owned()),
        target_service: None,
        app_version: Some("0.3.0".into()),
        git_revision: Some("1234abcd".into()),
        build_unix_ms: Some(1_700_000_000_000),
        update_sequence: Some(9),
        phone_cosign: false,
        cosignature_out: None,
    };
    let result = time::timeout(
        Duration::from_secs(2),
        invoke_with_client(
            args.into_request().unwrap(),
            CancellationToken::new(),
            Some(client),
        ),
    )
    .await
    .unwrap()
    .unwrap();
    server.await.unwrap();

    let AppResult::SignArtifact(report) = result else {
        panic!("expected AppResult::SignArtifact");
    };
    assert_eq!(report.signed_sha256, expected_signed_hash);
    assert_eq!(report.signer_thumbprint_sha256, "D".repeat(64));
    assert_eq!(
        report.manifest_path.as_deref(),
        Some(manifest_out.to_string_lossy().as_ref())
    );
    let manifest: SignedUpdateManifest =
        facet_json::from_str(&fs::read_to_string(&manifest_out).unwrap()).unwrap();
    assert_eq!(manifest.schema_version, 1);
    assert_eq!(manifest.target_service, "teamy-mft-daemon");
    assert_eq!(manifest.app_version, "0.3.0");
    assert_eq!(manifest.git_revision, "1234abcd");
    assert_eq!(manifest.build_unix_ms, 1_700_000_000_000);
    assert_eq!(manifest.update_sequence, 9);
    assert_eq!(manifest.exe_sha256, expected_signed_hash);

    let _ = fs::remove_dir_all(&temp_dir);
}

#[tokio::test]
async fn sign_with_phone_cosign_writes_manifest_and_cosignature_file() {
    use super::signing::artifact_integrity::verify_regular_file_and_hash;
    use super::signing_profile::SigningProfile;
    use crate::cli::sign::SignArgs;
    use crate::cli::sign::SignTierArg;
    use crate::paths::AppHome;
    use std::env;
    use std::fs;

    let temp_dir = env::temp_dir().join(format!("teamy-dispatch-cosign-{}", Uuid::new_v4()));
    fs::create_dir_all(&temp_dir).unwrap();
    let home = AppHome(temp_dir.join("home"));
    SigningProfile {
        account: Some("synthetic-account".into()),
        service_update_pfx_ref: Some("op://Synthetic/ServiceSigning/pfx_base64".into()),
        service_update_passphrase_ref: Some("op://Synthetic/ServiceSigning/pfx_passphrase".into()),
        timestamp_url: Some("https://timestamp.example.invalid/rfc3161".into()),
        ..SigningProfile::default()
    }
    .save(&home)
    .unwrap();

    let artifact = temp_dir.join("candidate.exe");
    fs::write(&artifact, b"synthetic candidate exe").unwrap();
    let expected_pre_hash = verify_regular_file_and_hash(&artifact).unwrap();
    let manifest_out = temp_dir.join("update-manifest.json");
    let cosig_out = temp_dir.join("update-manifest.cosig");
    let expected_signed_hash = "C".repeat(64);
    let expected_cosig = "MEUCIQDSyntheticCosignaturePayloadBase64==";

    let endpoint_name = format!(r"\\.\pipe\teamy-dispatch-cosign-{}", Uuid::new_v4());
    let pipe1 = pipe_security::create(&endpoint_name, true).unwrap();
    let mut pipe2 = pipe_security::create(&endpoint_name, false).unwrap();
    let client = Client::new(None).unwrap().with_endpoint(endpoint_name);
    let signed_hash_for_server = expected_signed_hash.clone();
    let server = tokio::spawn(async move {
        run_mock_sign_server(pipe1, expected_pre_hash, signed_hash_for_server.clone()).await;
        let header = receive(&mut pipe2).await;
        assert_eq!(header.operation, "phone-cosign-manifest");
        let manifest: SignedUpdateManifest = wire::read(&mut pipe2).await.unwrap();
        assert_eq!(manifest.exe_sha256, signed_hash_for_server);
        assert_eq!(manifest.update_sequence, 10);
        wire::write(&mut pipe2, &Response::code("phone-cosigned"))
            .await
            .unwrap();
        wire::write(
            &mut pipe2,
            &PhoneCosignManifestResult {
                cosignature_b64: expected_cosig.into(),
                cosigner_spki_b64: "SyntheticSpkiB64==".into(),
                cosigner_spki_sha256: "e".repeat(64),
                manifest_sha256: "f".repeat(64),
            },
        )
        .await
        .unwrap();
    });

    let sign_args = SignArgs {
        artifact_path: artifact.to_string_lossy().into_owned(),
        tier: SignTierArg::PrivilegedServiceUpdate,
        target_app: "teamy-mft-daemon".into(),
        purpose: "Sign and phone co-sign synthetic update".into(),
        requesting_app: None,
        account: None,
        pfx_ref: None,
        passphrase_ref: None,
        timestamp_url: None,
        app_home: Some(home.0.to_string_lossy().into_owned()),
        manifest_out: Some(manifest_out.to_string_lossy().into_owned()),
        target_service: None,
        app_version: Some("0.4.0".into()),
        git_revision: Some("beef5678".into()),
        build_unix_ms: Some(1_700_000_000_001),
        update_sequence: Some(10),
        phone_cosign: true,
        cosignature_out: Some(cosig_out.to_string_lossy().into_owned()),
    };
    let result = time::timeout(
        Duration::from_secs(2),
        invoke_with_client(
            sign_args.into_request().unwrap(),
            CancellationToken::new(),
            Some(client),
        ),
    )
    .await
    .unwrap()
    .unwrap();
    server.await.unwrap();

    let AppResult::SignArtifact(report) = result else {
        panic!("expected AppResult::SignArtifact");
    };
    assert_eq!(
        report.phone_cosignature_b64.as_deref(),
        Some(expected_cosig)
    );
    assert_eq!(
        report.phone_cosignature_path.as_deref(),
        Some(cosig_out.to_string_lossy().as_ref())
    );
    assert_eq!(fs::read_to_string(&cosig_out).unwrap(), expected_cosig);
    let _ = fs::remove_dir_all(&temp_dir);
}

#[tokio::test]
async fn standalone_phone_cosigner_export_and_cosign_manifest_dispatch() {
    use crate::cli::phone::cosigner::sign::PhoneCosignerSignArgs;
    use std::env;
    use std::fs;

    let temp_dir = env::temp_dir().join(format!("teamy-dispatch-standalone-{}", Uuid::new_v4()));
    fs::create_dir_all(&temp_dir).unwrap();
    let manifest_path = temp_dir.join("update-manifest.json");
    SignedUpdateManifest {
        schema_version: SignedUpdateManifest::SCHEMA_VERSION,
        target_service: "teamy-mft-daemon".into(),
        app_version: "0.4.0".into(),
        git_revision: "beef5678".into(),
        build_unix_ms: 1_700_000_000_001,
        update_sequence: 10,
        exe_sha256: "C".repeat(64),
    }
    .save_to_path(&manifest_path)
    .unwrap();
    let expected_cosig = "MEUCIQDSyntheticCosignaturePayloadBase64==";

    // 1. Standalone `phone-cosigner-export`.
    let (mut export_pipe, export_client) = endpoint();
    let export_server = tokio::spawn(async move {
        assert_eq!(
            receive(&mut export_pipe).await.operation,
            "phone-cosigner-export"
        );
        wire::write(&mut export_pipe, &Response::code("phone-cosigner"))
            .await
            .unwrap();
        wire::write(
            &mut export_pipe,
            &PhoneCosignerInfo {
                paired: true,
                registered: true,
                spki_b64: Some("SyntheticSpkiB64==".into()),
                spki_sha256: Some("e".repeat(64)),
            },
        )
        .await
        .unwrap();
    });
    let export_result = invoke_with_client(
        AppRequest::PhoneCosignerExport,
        CancellationToken::new(),
        Some(export_client),
    )
    .await
    .unwrap();
    export_server.await.unwrap();
    let AppResult::PhoneCosignerInfo(info) = export_result else {
        panic!("expected AppResult::PhoneCosignerInfo");
    };
    assert!(info.paired && info.registered);

    // 2. Standalone `phone-cosign-manifest --manifest <path> --cosignature-out <path>`.
    let standalone_out = temp_dir.join("standalone.cosig");
    let (mut cosign_pipe, cosign_client) = endpoint();
    let cosign_server = tokio::spawn(async move {
        assert_eq!(
            receive(&mut cosign_pipe).await.operation,
            "phone-cosign-manifest"
        );
        let manifest: SignedUpdateManifest = wire::read(&mut cosign_pipe).await.unwrap();
        assert_eq!(manifest.update_sequence, 10);
        wire::write(&mut cosign_pipe, &Response::code("phone-cosigned"))
            .await
            .unwrap();
        wire::write(
            &mut cosign_pipe,
            &PhoneCosignManifestResult {
                cosignature_b64: expected_cosig.into(),
                cosigner_spki_b64: "SyntheticSpkiB64==".into(),
                cosigner_spki_sha256: "e".repeat(64),
                manifest_sha256: "f".repeat(64),
            },
        )
        .await
        .unwrap();
    });
    let cosign_args = PhoneCosignerSignArgs {
        manifest: manifest_path.to_string_lossy().into_owned(),
        cosignature_out: Some(standalone_out.to_string_lossy().into_owned()),
        json: true,
    };
    let cosign_result = invoke_with_client(
        cosign_args.into_request().unwrap(),
        CancellationToken::new(),
        Some(cosign_client),
    )
    .await
    .unwrap();
    cosign_server.await.unwrap();
    let AppResult::PhoneCosignManifest(cosign_report) = cosign_result else {
        panic!("expected AppResult::PhoneCosignManifest");
    };
    assert_eq!(cosign_report.cosignature_b64, expected_cosig);
    assert_eq!(fs::read_to_string(&standalone_out).unwrap(), expected_cosig);
    let _ = fs::remove_dir_all(&temp_dir);
}

async fn run_mock_sign_apk_server(
    mut pipe: NamedPipeServer,
    expected_pre_hash: String,
    signed_hash: String,
    cert_sha: String,
    expected_output: String,
) {
    let header = receive(&mut pipe).await;
    assert_eq!(header.operation, "sign-artifact");
    let payload: SignArtifactRequest = wire::read(&mut pipe).await.unwrap();
    assert!(payload.is_apk());
    assert_eq!(payload.tier, SensitivityTier::AppCodeSigning);
    assert_eq!(payload.account, "synthetic-account");
    assert_eq!(
        payload.pfx_secret_ref,
        "op://Synthetic/AndroidSigning/keystore_base64"
    );
    assert_eq!(
        payload.passphrase_secret_ref,
        "op://Synthetic/AndroidSigning/keystore_passphrase"
    );
    assert_eq!(
        payload.apk_signing_alias.as_deref(),
        Some("teamy-broker-release")
    );
    assert_eq!(
        payload.apk_expected_signer_sha256.as_deref(),
        Some(cert_sha.as_str())
    );
    assert_eq!(
        payload.apk_output_path.as_deref(),
        Some(expected_output.as_str())
    );
    assert_eq!(payload.expected_sha256, expected_pre_hash);
    wire::write(&mut pipe, &Response::code("signed"))
        .await
        .unwrap();
    wire::write(
        &mut pipe,
        &SignArtifactResult {
            signed_sha256: signed_hash,
            signer_thumbprint_sha256: cert_sha,
            signer_subject: "CN=Synthetic Android Release".into(),
            tier: SensitivityTier::AppCodeSigning,
            used_remembered_grant: false,
            grant_expires_unix_ms: None,
        },
    )
    .await
    .unwrap();
}

#[tokio::test]
async fn sign_apk_command_dispatch_resolves_profile_and_sends_sign_artifact() {
    use super::signing::artifact_integrity::verify_regular_file_and_hash;
    use super::signing_profile::SigningProfile;
    use crate::cli::sign_apk::SignApkArgs;
    use crate::paths::AppHome;
    use std::env;
    use std::fs;

    let temp_dir = env::temp_dir().join(format!("teamy-dispatch-sign-apk-{}", Uuid::new_v4()));
    fs::create_dir_all(&temp_dir).unwrap();
    let home = AppHome(temp_dir.join("home"));
    let expected_cert_sha = "E".repeat(64);
    SigningProfile {
        account: Some("synthetic-account".into()),
        android_signing_keystore_ref: Some("op://Synthetic/AndroidSigning/keystore_base64".into()),
        android_signing_passphrase_ref: Some(
            "op://Synthetic/AndroidSigning/keystore_passphrase".into(),
        ),
        android_signing_alias: Some("teamy-broker-release".into()),
        android_signing_cert_sha256: Some(expected_cert_sha.clone()),
        ..SigningProfile::default()
    }
    .save(&home)
    .unwrap();

    let input_apk = temp_dir.join("aligned.apk");
    let output_apk = temp_dir.join("teamy-broker-release.apk");
    fs::write(&input_apk, b"synthetic aligned apk bytes").unwrap();
    let expected_pre_hash = verify_regular_file_and_hash(&input_apk).unwrap();
    let expected_signed_hash = "F".repeat(64);

    let (pipe, client) = endpoint();
    let server = tokio::spawn(run_mock_sign_apk_server(
        pipe,
        expected_pre_hash,
        expected_signed_hash.clone(),
        expected_cert_sha.clone(),
        output_apk.to_string_lossy().into_owned(),
    ));

    let args = SignApkArgs {
        artifact_path: input_apk.to_string_lossy().into_owned(),
        out: Some(output_apk.to_string_lossy().into_owned()),
        target_app: "teamy-broker-android".into(),
        purpose: "Sign Android release APK".into(),
        requesting_app: None,
        account: None,
        keystore_ref: None,
        passphrase_ref: None,
        alias: None,
        expected_signer_sha256: None,
        app_home: Some(home.0.to_string_lossy().into_owned()),
    };
    let result = time::timeout(
        Duration::from_secs(2),
        invoke_with_client(
            args.into_request().unwrap(),
            CancellationToken::new(),
            Some(client),
        ),
    )
    .await
    .unwrap()
    .unwrap();
    server.await.unwrap();

    let AppResult::SignArtifact(report) = result else {
        panic!("expected AppResult::SignArtifact");
    };
    assert_eq!(report.signed_sha256, expected_signed_hash);
    assert_eq!(report.signer_thumbprint_sha256, expected_cert_sha);
    assert_eq!(report.tier, SensitivityTier::AppCodeSigning);
    let _ = fs::remove_dir_all(&temp_dir);
}

fn sample_sign_tls_args(cert_out: &Path, key_out: &Path, app_home: Option<String>) -> SignTlsArgs {
    SignTlsArgs {
        cert_out: cert_out.to_string_lossy().into_owned(),
        key_out: key_out.to_string_lossy().into_owned(),
        target_app: "teamy-downloader".into(),
        purpose: "Issue loopback TLS cert".into(),
        common_name: None,
        dns: Vec::new(),
        ip: Vec::new(),
        validity_days: None,
        requesting_app: None,
        account: None,
        ca_pfx_ref: None,
        ca_passphrase_ref: None,
        expected_ca_sha256: None,
        app_home,
    }
}

#[tokio::test]
async fn sign_tls_command_dispatch_resolves_profile_and_defaults() {
    use super::signing_profile::SigningProfile;
    use crate::paths::AppHome;
    use std::env;
    use std::fs;

    let temp_dir = env::temp_dir().join(format!("teamy-dispatch-sign-tls-{}", Uuid::new_v4()));
    fs::create_dir_all(&temp_dir).unwrap();
    let home = AppHome(temp_dir.join("home"));
    let expected_ca_sha = "B".repeat(64);
    SigningProfile {
        account: Some("synthetic-account".into()),
        root_ca_pfx_ref: Some("op://Synthetic/RootCA/pfx_base64".into()),
        root_ca_passphrase_ref: Some("op://Synthetic/RootCA/pfx_passphrase".into()),
        root_ca_thumbprint_sha256: Some(expected_ca_sha.clone()),
        root_ca_label: Some("Teamy Synthetic Root CA".into()),
        ..SigningProfile::default()
    }
    .save(&home)
    .unwrap();

    let cert_out = temp_dir.join("localhost.crt");
    let key_out = temp_dir.join("localhost.key");
    let (mut pipe, client) = endpoint();
    let expected_cert = cert_out.to_string_lossy().into_owned();
    let expected_key = key_out.to_string_lossy().into_owned();
    let expected_sha_for_server = expected_ca_sha.clone();
    let server = tokio::spawn(async move {
        let header = receive(&mut pipe).await;
        assert_eq!(header.operation, "sign-tls");
        assert!(header.acquire.is_none());
        let payload: SignTlsRequest = wire::read(&mut pipe).await.unwrap();
        assert_eq!(payload.account, "synthetic-account");
        assert_eq!(
            payload.ca_pfx_secret_ref,
            "op://Synthetic/RootCA/pfx_base64"
        );
        assert_eq!(
            payload.ca_passphrase_secret_ref,
            "op://Synthetic/RootCA/pfx_passphrase"
        );
        assert_eq!(
            payload.expected_ca_sha256.as_deref(),
            Some(expected_sha_for_server.as_str())
        );
        assert_eq!(payload.common_name, "localhost");
        assert_eq!(payload.dns_names, vec!["localhost"]);
        assert_eq!(payload.ip_addresses, vec!["127.0.0.1", "::1"]);
        assert_eq!(payload.validity_days, 395);
        assert_eq!(payload.cert_out_path, expected_cert);
        assert_eq!(payload.key_out_path, expected_key);

        wire::write(&mut pipe, &Response::code("signed"))
            .await
            .unwrap();
        wire::write(
            &mut pipe,
            &SignTlsResult {
                cert_path: payload.cert_out_path,
                key_path: payload.key_out_path,
                leaf_thumbprint_sha256: "A".repeat(64),
                ca_thumbprint_sha256: expected_sha_for_server,
                subject: "CN=localhost, O=TeamDman".into(),
                sans: vec![
                    "DNS:localhost".into(),
                    "IP:127.0.0.1".into(),
                    "IP:::1".into(),
                ],
                not_before_utc: "2026-01-01T00:00:00Z".into(),
                not_after_utc: "2027-01-31T00:00:00Z".into(),
                tier: SensitivityTier::LocalTlsCertificate,
            },
        )
        .await
        .unwrap();
    });

    let args = sample_sign_tls_args(
        &cert_out,
        &key_out,
        Some(home.0.to_string_lossy().into_owned()),
    );
    let result = time::timeout(
        Duration::from_secs(2),
        invoke_with_client(
            args.into_request().unwrap(),
            CancellationToken::new(),
            Some(client),
        ),
    )
    .await
    .unwrap()
    .unwrap();
    server.await.unwrap();

    let AppResult::SignTls(report) = result else {
        panic!("expected AppResult::SignTls");
    };
    assert_eq!(report.tier, SensitivityTier::LocalTlsCertificate);
    assert_eq!(report.ca_thumbprint_sha256, expected_ca_sha);
    assert_eq!(report.subject, "CN=localhost, O=TeamDman");
    let _ = fs::remove_dir_all(&temp_dir);
}

#[test]
fn sign_tls_cli_rejects_non_loopback_sans_out_of_range_validity_and_csv() {
    use crate::cli::output_policy;

    let cert_out = Path::new(r"C:\Temp\localhost.crt");
    let key_out = Path::new(r"C:\Temp\localhost.key");

    let cmd = Command::SignTls(sample_sign_tls_args(cert_out, key_out, None));
    let _ = output_policy::validate(&cmd, Some(OutputFormat::Csv)).unwrap_err();
    output_policy::validate(&cmd, Some(OutputFormat::Json)).unwrap();
    output_policy::validate(&cmd, Some(OutputFormat::Text)).unwrap();

    let mut bad_dns = sample_sign_tls_args(cert_out, key_out, None);
    bad_dns.dns = vec!["example.com".into()];
    let _ = bad_dns.into_request().unwrap_err();

    let mut bad_ip = sample_sign_tls_args(cert_out, key_out, None);
    bad_ip.ip = vec!["8.8.8.8".into()];
    let _ = bad_ip.into_request().unwrap_err();

    let mut zero_days = sample_sign_tls_args(cert_out, key_out, None);
    zero_days.validity_days = Some(0);
    let _ = zero_days.into_request().unwrap_err();

    let mut too_many_days = sample_sign_tls_args(cert_out, key_out, None);
    too_many_days.validity_days = Some(398);
    let _ = too_many_days.into_request().unwrap_err();
}
