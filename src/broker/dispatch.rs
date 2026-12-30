use super::app_request::AppRequest;
use super::app_request::AutostartAction;
use super::app_result::AppResult;
use super::app_result::StartReport;
use super::grants::GrantRevokeScope;
use super::grants::GrantStore;
use super::phone::PhonePairReport;
use super::phone::config::PhoneConnectionString;
use super::phone::config::PhoneProfile;
use super::phone::config::phone_config_error::PhoneConfigError;
use super::phone_authorization_mode::PhoneAuthorizationMode;
use super::phone_authorization_request::PhoneAuthorizationRequest;
use super::phone_cosign_manifest_command_request::PhoneCosignManifestCommandRequest;
use super::phone_cosign_manifest_report::PhoneCosignManifestReport;
use super::phone_cosign_manifest_report::write_cosignature_b64;
use super::purge_scope::PurgeScope;
use super::sign_apk_command_request::SignApkCommandRequest;
use super::sign_command_report::SignCommandReport;
use super::sign_command_request::SignCommandRequest;
use super::sign_tls_command_request::SignTlsCommandRequest;
use super::signing::EncryptedKeystoreCache;
use super::signing::SignedUpdateManifest;
use super::signing::artifact_integrity::verify_regular_file_and_hash;
use super::signing_profile::SigningProfile;
use crate::cli::log_format::LogFormat;
use crate::paths::AppHome;
use crate::platform::autostart;
use crate::platform::detached_process;
use crate::platform::interactive_desktop;
use crate::platform::tray_console;
use crate::platform::user_setup;
use crate::platform::user_setup::SetupError;
use crate::protocol::FailureKind;
use crate::protocol::Request;
use crate::protocol::SensitivityTier;
use crate::protocol::SignArtifactRequest;
use crate::protocol::SignTlsRequest;
use crate::protocol::wire;
use crate::sdk::Client;
use crate::terminal::TerminalLoggingHandle;
use crate::ui::phone_wizard::PhoneWizardRequest;
use crate::ui::phone_wizard::PhoneWizardRunner;
use std::env;
use std::io;
use std::io::IsTerminal;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use std::time::Instant;
use teamy_cancellation::CancellationToken;
use tokio::time;

/// # Errors
/// Returns validation, cancellation, provider, transport or persistence failures.
pub async fn invoke(
    request: AppRequest,
    cancellation: CancellationToken,
) -> eyre::Result<AppResult> {
    invoke_with_client(request, cancellation, None).await
}

pub(crate) async fn invoke_with_client(
    request: AppRequest,
    cancellation: CancellationToken,
    supplied_client: Option<Client>,
) -> eyre::Result<AppResult> {
    let terminal_logging = TerminalLoggingHandle::inactive(LogFormat::Text);
    invoke_with_client_and_logging(request, cancellation, supplied_client, &terminal_logging).await
}

pub(crate) async fn invoke_with_client_and_logging(
    request: AppRequest,
    cancellation: CancellationToken,
    supplied_client: Option<Client>,
    terminal_logging: &TerminalLoggingHandle,
) -> eyre::Result<AppResult> {
    crate::bail_if_cancelled(&cancellation)?;
    match request {
        AppRequest::PhoneConfig(request) => Ok(AppResult::PhoneConfig(request.invoke()?)),
        AppRequest::Preferences(request) => Ok(AppResult::Preferences(request.invoke()?)),
        AppRequest::SigningProfile(request) => {
            Ok(AppResult::SigningProfile(Box::new(request.invoke()?)))
        }
        AppRequest::SignArtifact(request) => sign_artifact(*request, supplied_client).await,
        AppRequest::SignApk(request) => sign_apk(*request, supplied_client).await,
        AppRequest::SignTls(request) => sign_tls(*request, supplied_client).await,
        AppRequest::Setup { op_executable } => {
            super::setup::run(op_executable).await.map(AppResult::Setup)
        }
        AppRequest::Start {
            op_executable,
            no_tray,
        } => start(op_executable, no_tray, supplied_client).await,
        AppRequest::Serve {
            op_executable,
            no_tray,
        } => serve(op_executable, no_tray, cancellation).await,
        AppRequest::Autostart(action) => autostart_command(action),
        AppRequest::Cleanup(id) => {
            super::persistence::cleanup(id.as_str(), false)?;
            Ok(AppResult::Completed)
        }
        AppRequest::PreviewProposal => Ok(AppResult::PreviewProposal),
        AppRequest::ApprovalPreview => {
            let client = control_client(supplied_client)?.with_deadlines(
                Duration::from_secs(5),
                Duration::from_secs(super::preferences::APPROVAL_DIALOG_MAX_TIMEOUT_SECONDS + 10),
            );
            // Closing this request's pipe cancels its ephemeral dialog on the resident.
            await_cancellable(client.approval_preview(), &cancellation)
                .await
                .map(AppResult::ApprovalPreview)
        }
        AppRequest::Status => {
            let client = control_client(supplied_client)?;
            await_cancellable(client.status(), &cancellation)
                .await
                .map(AppResult::Status)
        }
        AppRequest::PhoneStatus | AppRequest::PhoneList => {
            phone_read_control(
                matches!(request, AppRequest::PhoneStatus),
                &cancellation,
                supplied_client,
            )
            .await
        }
        AppRequest::PhoneCosignerExport => {
            let client = control_client(supplied_client)?;
            await_cancellable(client.phone_cosigner_export(), &cancellation)
                .await
                .map(AppResult::PhoneCosignerInfo)
        }
        AppRequest::PhoneCosignManifest(request) => {
            phone_cosign_manifest(request, &cancellation, supplied_client).await
        }
        AppRequest::PairingInspect(attempt_id) => {
            let client = control_client(supplied_client)?;
            await_cancellable(client.pairing_inspect(attempt_id.as_str()), &cancellation)
                .await
                .map(AppResult::PairingInspection)
        }
        // Mutations retain their bounded exchange until its response is known. Dropping
        // the future cannot undo a request already written; never retry these controls.
        AppRequest::PhonePair => phone_pair_control(supplied_client).await,
        AppRequest::PhoneRevoke => phone_revoke_control(supplied_client).await,
        AppRequest::PhoneWizard(wizard_request) => {
            phone_wizard(
                wizard_request,
                cancellation,
                supplied_client,
                terminal_logging,
            )
            .await
        }
        AppRequest::PhoneAuthorize(request) => phone_authorize(request, supplied_client).await,
        AppRequest::PairingCancel(attempt_id) => control_client(supplied_client)?
            .pairing_cancel(attempt_id.as_str())
            .await
            .map(AppResult::PairingConfirmation),
        AppRequest::PairingConfirm { attempt_id, code } => control_client(supplied_client)?
            .with_deadlines(Duration::from_secs(5), Duration::from_secs(5))
            .pairing_confirm(attempt_id.as_str(), &code)
            .await
            .map(AppResult::PairingConfirmation),
        AppRequest::Purge(scope) => purge_leases(scope, supplied_client).await,
        AppRequest::GrantsList => grants_list(&cancellation, supplied_client).await,
        AppRequest::GrantsShow(id) => grants_show(id, &cancellation, supplied_client).await,
        AppRequest::GrantsRevoke(scope) => grants_revoke(scope, supplied_client).await,
        AppRequest::StopWhenIdle | AppRequest::StopForce => {
            stop_broker(matches!(request, AppRequest::StopForce), supplied_client).await
        }
    }
}

async fn purge_leases(
    scope: PurgeScope,
    supplied_client: Option<Client>,
) -> eyre::Result<AppResult> {
    let wire_id = match scope {
        PurgeScope::All => None,
        PurgeScope::Lease(id) => Some(id.into_string()),
    };
    control_client(supplied_client)?.purge(wire_id).await?;
    Ok(AppResult::Completed)
}

async fn stop_broker(force: bool, supplied_client: Option<Client>) -> eyre::Result<AppResult> {
    let client = control_client(supplied_client)?;
    if force {
        client.stop_force().await?;
    } else {
        client.stop().await?;
    }
    Ok(AppResult::Completed)
}

async fn phone_read_control(
    is_status: bool,
    cancellation: &CancellationToken,
    supplied_client: Option<Client>,
) -> eyre::Result<AppResult> {
    let operation = if is_status {
        "phone-status"
    } else {
        "phone-list"
    };
    let client = control_client(supplied_client)?;
    await_cancellable(client.phone_control(operation), cancellation)
        .await
        .map(AppResult::PhoneStatus)
}

async fn phone_pair_control(supplied_client: Option<Client>) -> eyre::Result<AppResult> {
    let status = control_client(supplied_client)?
        .phone_control("phone-pair")
        .await
        .map_err(|error| match error.to_string().as_str() {
            "phone pairing runtime missing" => {
                eyre::Report::new(PhoneConfigError::PairingRuntimeUnavailable)
            }
            "configured java executable unavailable" => {
                eyre::Report::new(PhoneConfigError::JavaUnavailable)
            }
            _ => error,
        })?;
    let connection_string = AppHome::resolve()
        .ok()
        .and_then(|home| PhoneProfile::load(&home).ok())
        .map(|profile| PhoneConnectionString::from_profile(&profile).to_uri_string());
    Ok(AppResult::PhonePair(PhonePairReport::from_status(
        status,
        connection_string,
    )))
}

async fn phone_revoke_control(supplied_client: Option<Client>) -> eyre::Result<AppResult> {
    control_client(supplied_client)?
        .phone_control("phone-revoke")
        .await
        .map(AppResult::PhoneStatus)
}

async fn phone_wizard(
    request: PhoneWizardRequest,
    cancellation: CancellationToken,
    supplied_client: Option<Client>,
    terminal_logging: &TerminalLoggingHandle,
) -> eyre::Result<AppResult> {
    let (report, ran_interactive) =
        PhoneWizardRunner::run(request, cancellation, supplied_client, terminal_logging).await?;
    if ran_interactive && io::stdout().is_terminal() {
        Ok(AppResult::Completed)
    } else {
        Ok(AppResult::PhoneWizard(report))
    }
}

fn build_sign_wire_request(request: &SignCommandRequest) -> eyre::Result<SignArtifactRequest> {
    let profile = match &request.app_home {
        Some(home) => SigningProfile::load_optional(home)?,
        None => AppHome::resolve()
            .ok()
            .and_then(|home| SigningProfile::load_optional(&home).ok().flatten()),
    };
    let (profile_pfx, profile_pass) = profile
        .as_ref()
        .map_or((None, None), |p| p.refs_for_tier(request.tier));

    let account = request
        .account
        .clone()
        .or_else(|| profile.as_ref().and_then(|p| p.account.clone()))
        .ok_or_else(|| {
            eyre::eyre!(
                "signing account required: pass --account or configure `teamy-broker signing-profile set --account ...`"
            )
        })?;
    let pfx_secret_ref = request
        .pfx_secret_ref
        .clone()
        .or_else(|| profile_pfx.map(str::to_owned))
        .ok_or_else(|| {
            eyre::eyre!(
                "PFX secret reference required: pass --pfx-ref or configure `teamy-broker signing-profile set`"
            )
        })?;
    let passphrase_secret_ref = request
        .passphrase_secret_ref
        .clone()
        .or_else(|| profile_pass.map(str::to_owned))
        .ok_or_else(|| {
            eyre::eyre!(
                "passphrase secret reference required: pass --passphrase-ref or configure `teamy-broker signing-profile set`"
            )
        })?;
    let timestamp_url = request
        .timestamp_url
        .clone()
        .or_else(|| profile.as_ref().and_then(|p| p.timestamp_url.clone()));

    let expected_sha256 = verify_regular_file_and_hash(&request.artifact_path)?;
    let artifact_path_str = request
        .artifact_path
        .to_str()
        .ok_or_else(|| eyre::eyre!("artifact path must be valid UTF-8"))?
        .to_owned();

    let wire_request = SignArtifactRequest {
        account,
        pfx_secret_ref,
        passphrase_secret_ref,
        tier: request.tier,
        artifact_path: artifact_path_str,
        expected_sha256,
        target_app: request.target_app.clone(),
        purpose: request.purpose.clone(),
        requesting_app: request.requesting_app.clone(),
        timestamp_url,
        apk_signing_alias: None,
        apk_expected_signer_sha256: None,
        apk_output_path: None,
    };
    wire_request.validate()?;
    Ok(wire_request)
}

fn build_sign_apk_wire_request(
    request: &SignApkCommandRequest,
) -> eyre::Result<SignArtifactRequest> {
    let profile = match &request.app_home {
        Some(home) => SigningProfile::load_optional(home)?,
        None => AppHome::resolve()
            .ok()
            .and_then(|home| SigningProfile::load_optional(&home).ok().flatten()),
    };

    let account = request
        .account
        .clone()
        .or_else(|| profile.as_ref().and_then(|p| p.account.clone()))
        .ok_or_else(|| {
            eyre::eyre!(
                "signing account required: pass --account or configure `teamy-broker signing-profile set --account ...`"
            )
        })?;
    let pfx_secret_ref = request
        .keystore_secret_ref
        .clone()
        .or_else(|| {
            profile
                .as_ref()
                .and_then(|p| p.android_signing_keystore_ref.clone())
        })
        .ok_or_else(|| {
            eyre::eyre!(
                "Android keystore secret reference required: pass --keystore-ref or configure `teamy-broker signing-profile set --android-signing-keystore-ref ...`"
            )
        })?;
    let passphrase_secret_ref = request
        .passphrase_secret_ref
        .clone()
        .or_else(|| {
            profile
                .as_ref()
                .and_then(|p| p.android_signing_passphrase_ref.clone())
        })
        .ok_or_else(|| {
            eyre::eyre!(
                "Android keystore passphrase reference required: pass --passphrase-ref or configure `teamy-broker signing-profile set --android-signing-passphrase-ref ...`"
            )
        })?;
    let apk_signing_alias = request
        .alias
        .clone()
        .or_else(|| {
            profile
                .as_ref()
                .and_then(|p| p.android_signing_alias.clone())
        })
        .ok_or_else(|| {
            eyre::eyre!(
                "Android signing alias required: pass --alias or configure `teamy-broker signing-profile set --android-signing-alias ...`"
            )
        })?;
    let apk_expected_signer_sha256 = request
        .expected_signer_sha256
        .clone()
        .or_else(|| {
            profile
                .as_ref()
                .and_then(|p| p.android_signing_cert_sha256.clone())
        })
        .ok_or_else(|| {
            eyre::eyre!(
                "Expected Android signer SHA-256 required: pass --expected-signer-sha256 or configure `teamy-broker signing-profile set --android-signing-cert-sha256 ...`"
            )
        })?;

    let expected_sha256 = verify_regular_file_and_hash(&request.artifact_path)?;
    let artifact_path_str = request
        .artifact_path
        .to_str()
        .ok_or_else(|| eyre::eyre!("APK artifact path must be valid UTF-8"))?
        .to_owned();
    let apk_output_path = request
        .output_path
        .as_ref()
        .map(|path| {
            path.to_str()
                .ok_or_else(|| eyre::eyre!("APK output path must be valid UTF-8"))
                .map(str::to_owned)
        })
        .transpose()?;

    let wire_request = SignArtifactRequest {
        account,
        pfx_secret_ref,
        passphrase_secret_ref,
        tier: SensitivityTier::AppCodeSigning,
        artifact_path: artifact_path_str,
        expected_sha256,
        target_app: request.target_app.clone(),
        purpose: request.purpose.clone(),
        requesting_app: request.requesting_app.clone(),
        timestamp_url: None,
        apk_signing_alias: Some(apk_signing_alias),
        apk_expected_signer_sha256: Some(apk_expected_signer_sha256.to_ascii_uppercase()),
        apk_output_path,
    };
    wire_request.validate()?;
    Ok(wire_request)
}

async fn sign_apk(
    request: SignApkCommandRequest,
    supplied_client: Option<Client>,
) -> eyre::Result<AppResult> {
    let wire_request = build_sign_apk_wire_request(&request)?;
    let client = match supplied_client {
        Some(client) => client,
        None => Client::autostart()?.with_deadlines(
            Duration::from_secs(10),
            Duration::from_secs(super::preferences::APPROVAL_DIALOG_MAX_TIMEOUT_SECONDS + 130),
        ),
    };
    let result = client.sign_artifact(wire_request).await?;
    Ok(AppResult::SignArtifact(SignCommandReport::from_result(
        result, None, None, None,
    )))
}

fn build_sign_tls_wire_request(request: &SignTlsCommandRequest) -> eyre::Result<SignTlsRequest> {
    let profile = match &request.app_home {
        Some(home) => SigningProfile::load_optional(home)?,
        None => AppHome::resolve()
            .ok()
            .and_then(|home| SigningProfile::load_optional(&home).ok().flatten()),
    };

    let account = request
        .account
        .clone()
        .or_else(|| profile.as_ref().and_then(|p| p.account.clone()))
        .ok_or_else(|| {
            eyre::eyre!(
                "signing account required: pass --account or configure `teamy-broker signing-profile set --account ...`"
            )
        })?;
    let ca_pfx_secret_ref = request
        .ca_pfx_secret_ref
        .clone()
        .or_else(|| profile.as_ref().and_then(|p| p.root_ca_pfx_ref.clone()))
        .ok_or_else(|| {
            eyre::eyre!(
                "Root CA PFX secret reference required: pass --ca-pfx-ref or configure `teamy-broker signing-profile set --root-ca-pfx-ref ...`"
            )
        })?;
    let ca_passphrase_secret_ref = request
        .ca_passphrase_secret_ref
        .clone()
        .or_else(|| {
            profile
                .as_ref()
                .and_then(|p| p.root_ca_passphrase_ref.clone())
        })
        .ok_or_else(|| {
            eyre::eyre!(
                "Root CA passphrase secret reference required: pass --ca-passphrase-ref or configure `teamy-broker signing-profile set --root-ca-passphrase-ref ...`"
            )
        })?;
    let expected_ca_sha256 = request
        .expected_ca_sha256
        .clone()
        .or_else(|| {
            profile
                .as_ref()
                .and_then(|p| p.root_ca_thumbprint_sha256.clone())
        })
        .map(|sha| sha.to_ascii_uppercase());

    let cert_out_path = request
        .cert_out
        .to_str()
        .ok_or_else(|| eyre::eyre!("certificate output path must be valid UTF-8"))?
        .to_owned();
    let key_out_path = request
        .key_out
        .to_str()
        .ok_or_else(|| eyre::eyre!("private key output path must be valid UTF-8"))?
        .to_owned();

    let wire_request = SignTlsRequest {
        account,
        ca_pfx_secret_ref,
        ca_passphrase_secret_ref,
        expected_ca_sha256,
        cert_out_path,
        key_out_path,
        common_name: request.common_name.clone(),
        dns_names: request.dns_names.clone(),
        ip_addresses: request.ip_addresses.clone(),
        validity_days: request.validity_days,
        target_app: request.target_app.clone(),
        purpose: request.purpose.clone(),
        requesting_app: request.requesting_app.clone(),
    };
    wire_request.validate()?;
    Ok(wire_request)
}

async fn sign_tls(
    request: SignTlsCommandRequest,
    supplied_client: Option<Client>,
) -> eyre::Result<AppResult> {
    let wire_request = build_sign_tls_wire_request(&request)?;
    let client = match supplied_client {
        Some(client) => client,
        None => Client::autostart()?.with_deadlines(
            Duration::from_secs(10),
            Duration::from_secs(super::preferences::APPROVAL_DIALOG_MAX_TIMEOUT_SECONDS + 130),
        ),
    };
    let result = client.sign_tls(wire_request).await?;
    Ok(AppResult::SignTls(result))
}

async fn sign_artifact(
    request: SignCommandRequest,
    supplied_client: Option<Client>,
) -> eyre::Result<AppResult> {
    let wire_request = build_sign_wire_request(&request)?;
    let client = match supplied_client {
        Some(client) => client,
        None => Client::autostart()?.with_deadlines(
            Duration::from_secs(10),
            Duration::from_secs(super::preferences::APPROVAL_DIALOG_MAX_TIMEOUT_SECONDS + 130),
        ),
    };
    let result = client.sign_artifact(wire_request).await?;

    let (manifest_path, built_manifest) = if let Some(spec) = request.manifest {
        let build_unix_ms = match spec.build_unix_ms {
            Some(ts) => ts,
            None => wire::unix_ms()?,
        };
        let manifest = SignedUpdateManifest {
            schema_version: SignedUpdateManifest::SCHEMA_VERSION,
            target_service: spec.target_service,
            app_version: spec.app_version,
            git_revision: spec.git_revision,
            build_unix_ms,
            update_sequence: spec.update_sequence,
            exe_sha256: result.signed_sha256.clone(),
        };
        manifest.save_to_path(&spec.manifest_out)?;
        (
            Some(spec.manifest_out.to_string_lossy().into_owned()),
            Some(manifest),
        )
    } else {
        (None, None)
    };

    let (phone_cosignature_b64, phone_cosignature_path) = if request.phone_cosign {
        let manifest =
            built_manifest.ok_or_else(|| eyre::eyre!("--phone-cosign requires --manifest-out"))?;
        let cosigned = client.phone_cosign_manifest(manifest).await?;
        let cosig_path = if let Some(dest) = request.cosignature_out {
            write_cosignature_b64(&dest, &cosigned.cosignature_b64)?;
            Some(dest.to_string_lossy().into_owned())
        } else {
            None
        };
        (Some(cosigned.cosignature_b64), cosig_path)
    } else {
        (None, None)
    };

    Ok(AppResult::SignArtifact(SignCommandReport::from_result(
        result,
        manifest_path,
        phone_cosignature_b64,
        phone_cosignature_path,
    )))
}

async fn phone_cosign_manifest(
    request: PhoneCosignManifestCommandRequest,
    cancellation: &CancellationToken,
    supplied_client: Option<Client>,
) -> eyre::Result<AppResult> {
    let manifest = SignedUpdateManifest::load_from_path(&request.manifest_path)?;
    let client = match supplied_client {
        Some(client) => client,
        None => Client::new(None)?.with_deadlines(Duration::from_secs(5), Duration::from_secs(75)),
    };
    let cosigned = await_cancellable(client.phone_cosign_manifest(manifest), cancellation).await?;
    let cosignature_path = if let Some(dest) = request.cosignature_out {
        write_cosignature_b64(&dest, &cosigned.cosignature_b64)?;
        Some(dest.to_string_lossy().into_owned())
    } else {
        None
    };
    Ok(AppResult::PhoneCosignManifest(
        PhoneCosignManifestReport::from_result(cosigned, cosignature_path),
    ))
}

async fn grants_list(
    cancellation: &CancellationToken,
    supplied_client: Option<Client>,
) -> eyre::Result<AppResult> {
    let client = control_client(supplied_client)?;
    await_cancellable(client.list_remembered_grants(), cancellation)
        .await
        .map(AppResult::RememberedGrants)
}

async fn grants_show(
    id: super::grants::GrantId,
    cancellation: &CancellationToken,
    supplied_client: Option<Client>,
) -> eyre::Result<AppResult> {
    let client = control_client(supplied_client)?;
    await_cancellable(client.show_remembered_grant(id.into_string()), cancellation)
        .await
        .map(AppResult::RememberedGrant)
}

async fn grants_revoke(
    scope: GrantRevokeScope,
    supplied_client: Option<Client>,
) -> eyre::Result<AppResult> {
    let wire_id = match scope {
        GrantRevokeScope::All => None,
        GrantRevokeScope::Grant(id) => Some(id.into_string()),
    };
    control_client(supplied_client)?
        .revoke_remembered_grants(wire_id)
        .await
        .map(AppResult::RememberedGrantsRevoked)
}

async fn phone_authorize(
    request: PhoneAuthorizationRequest,
    supplied_client: Option<Client>,
) -> eyre::Result<AppResult> {
    let (acquire, mode) = request.into_parts();
    let operation = match mode {
        PhoneAuthorizationMode::DesktopOnly => "phone-authorize-desktop",
        PhoneAuthorizationMode::AllowSupply => "phone-authorize-supply",
        PhoneAuthorizationMode::SyntheticFixture => "phone-authorize-fixture",
    };
    let wire_request = Request {
        operation: operation.into(),
        acquire: Some(acquire),
        lease_id: None,
    };
    control_client(supplied_client)?
        .phone_authorize_once(wire_request)
        .await
        .map(AppResult::PhoneStatus)
}

fn autostart_command(action: AutostartAction) -> eyre::Result<AppResult> {
    let report = match action {
        AutostartAction::Status => autostart::status_for_current_exe()?,
        AutostartAction::Enable => {
            let _setup = user_setup::require_for_current_user()?;
            autostart::enable_for_current_exe()?
        }
        AutostartAction::Disable => autostart::disable()?,
    };
    Ok(AppResult::Autostart(report))
}

async fn start(
    op_executable: Option<PathBuf>,
    no_tray: bool,
    supplied_client: Option<Client>,
) -> eyre::Result<AppResult> {
    let _setup = user_setup::require_for_current_user()?;
    interactive_desktop::ensure_interactive_desktop()?;
    let client = control_client(supplied_client)?;
    if client.status().await?.running {
        return Ok(AppResult::Start(StartReport {
            started: false,
            already_running: true,
            running: true,
        }));
    }
    let exe =
        env::current_exe().map_err(|_redacted| eyre::eyre!("broker executable unavailable"))?;
    let mut args = vec!["serve".to_owned()];
    if let Some(op_path) = op_executable {
        let op_str = op_path.to_str().ok_or(SetupError::OpExecutableMissing)?;
        args.push("--op-executable".to_owned());
        args.push(op_str.to_owned());
    }
    if no_tray {
        args.push("--no-tray".to_owned());
    }
    detached_process::spawn(&exe, &args)?;
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if client.status().await?.running {
            return Ok(AppResult::Start(StartReport {
                started: true,
                already_running: false,
                running: true,
            }));
        }
        eyre::ensure!(
            Instant::now() < deadline,
            "broker readiness deadline exceeded"
        );
        time::sleep(Duration::from_millis(50)).await;
    }
}

async fn serve(
    op_executable: Option<PathBuf>,
    no_tray: bool,
    cancellation: CancellationToken,
) -> eyre::Result<AppResult> {
    let setup = user_setup::require_for_current_user()?;
    interactive_desktop::ensure_interactive_desktop()?;
    if !no_tray {
        tray_console::detach_default_console_if_uninherited();
    }
    let op_executable = op_executable.unwrap_or_else(|| PathBuf::from(setup.op_executable));
    eyre::ensure!(
        !op_executable.as_os_str().is_empty(),
        "provider executable required"
    );
    tracing::info!(phase = "engine-create", "Broker startup");
    let grants = Arc::new(GrantStore::current_user()?);
    let keystore_cache = Arc::new(EncryptedKeystoreCache::current_user()?);
    let engine = Arc::new(
        super::engine::Engine::new(
            Arc::new(super::one_password::OnePassword {
                executable: op_executable,
            }),
            Arc::new(super::native_approval::NativeApproval),
            Arc::new(super::native_storage::NativeStorage),
        )
        .with_grant_store(grants)
        .with_keystore_cache(keystore_cache)
        .with_live_preferences(),
    );
    tracing::info!(phase = "engine-ready", "Broker startup");
    super::server::serve_with_tray(engine, cancellation, !no_tray).await?;
    Ok(AppResult::Completed)
}

fn control_client(supplied: Option<Client>) -> eyre::Result<Client> {
    Ok(supplied
        .map_or_else(|| Client::new(None), Ok)?
        .with_deadlines(Duration::from_secs(5), Duration::from_secs(10)))
}

async fn await_cancellable<T>(
    operation: impl Future<Output = eyre::Result<T>>,
    cancellation: &CancellationToken,
) -> eyre::Result<T> {
    tokio::select! {
        biased;
        () = async {
            while !cancellation.is_cancelled() {
                time::sleep(Duration::from_millis(20)).await;
            }
        } => Err(FailureKind::RequestCancelled.into()),
        result = operation => result,
    }
}
