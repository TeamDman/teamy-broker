use super::approval_dialog_model::ApprovalDialogMode;
use super::approval_dialog_model::ApprovalDialogSpec;
use super::approval_dialog_model::ApprovalMetadataRow;
use super::approval_dialog_outcome::ApprovalDialogOutcome;
use super::fullscreen_guard;
use super::fullscreen_guard::FullscreenGameState;
use crate::broker::grants::ApprovalDuration;
use crate::broker::preferences::ApprovalCooldowns;
use crate::broker::preferences::UserPreferences;
use crate::broker::shared_preview::SharedPreview;
use crate::broker::work_guard::WorkGuard;
use crate::protocol::AcquireRequest;
use crate::protocol::ApprovalPreviewDisposition;
use crate::protocol::ApprovalPreviewResult;
use crate::protocol::Backend;
use crate::protocol::FailureKind;
use crate::protocol::SensitivityTier;
use crate::protocol::SignArtifactRequest;
use crate::protocol::wire;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use windows_sys::Win32::System::Threading::GetCurrentProcessId;
use windows_sys::Win32::System::Threading::GetStartupInfoW;
use windows_sys::Win32::System::Threading::STARTUPINFOW;

/// # Errors
/// Returns a typed failure if approval is unavailable, cancelled or expired.
pub fn approve(request: &AcquireRequest, pid: u32, cancel: &Arc<AtomicBool>) -> eyre::Result<bool> {
    approve_tracked(request, pid, cancel, None)
}

pub(crate) fn approve_tracked(
    request: &AcquireRequest,
    pid: u32,
    cancel: &Arc<AtomicBool>,
    work: Option<WorkGuard>,
) -> eyre::Result<bool> {
    approve_tracked_with_duration(request, pid, cancel, work).map(|duration| duration.is_some())
}

pub(crate) fn approve_tracked_with_duration(
    request: &AcquireRequest,
    pid: u32,
    cancel: &Arc<AtomicBool>,
    work: Option<WorkGuard>,
) -> eyre::Result<Option<ApprovalDuration>> {
    let preferences = UserPreferences::load_for_dialog();
    approve_tracked_with_duration_using_guard(
        request,
        pid,
        cancel,
        work,
        preferences,
        fullscreen_guard::detect_fullscreen_game(),
    )
}

pub(crate) fn approve_tracked_with_duration_using_guard(
    request: &AcquireRequest,
    pid: u32,
    cancel: &Arc<AtomicBool>,
    work: Option<WorkGuard>,
    preferences: UserPreferences,
    fullscreen_state: FullscreenGameState,
) -> eyre::Result<Option<ApprovalDuration>> {
    if preferences.suppress_desktop_dialog_in_fullscreen && fullscreen_state.is_fullscreen() {
        tracing::info!(
            fullscreen_state = ?fullscreen_state,
            phone_available = false,
            "Suppressed desktop approval dialog during fullscreen application"
        );
        return Err(FailureKind::ApprovalUnavailable.into());
    }
    eyre::ensure!(
        super::interactive_desktop::is_current_interactive_default(),
        FailureKind::ApprovalUnavailable
    );
    let outcome = credential_shared_inner(request, pid, cancel, work, None, preferences)?;
    eyre::ensure!(
        outcome.preview.task_dialog_hresult >= 0,
        FailureKind::ApprovalUnavailable
    );
    match outcome.preview.disposition {
        ApprovalPreviewDisposition::ApprovedTest => {
            let duration = outcome
                .duration
                .validate_against_cap(preferences.max_grant_duration.as_u64())
                .unwrap_or(ApprovalDuration::Once15m);
            Ok(Some(duration))
        }
        ApprovalPreviewDisposition::DeniedTest | ApprovalPreviewDisposition::Closed => Ok(None),
        ApprovalPreviewDisposition::Cancelled => Err(FailureKind::RequestCancelled.into()),
        ApprovalPreviewDisposition::TimedOut => Err(FailureKind::ApprovalTimedOut.into()),
        ApprovalPreviewDisposition::Unavailable => Err(FailureKind::ApprovalUnavailable.into()),
    }
}

pub(crate) fn approve_signing_tracked_with_duration(
    request: &SignArtifactRequest,
    pid: u32,
    cancel: &Arc<AtomicBool>,
    work: Option<WorkGuard>,
) -> eyre::Result<Option<ApprovalDuration>> {
    let preferences = UserPreferences::load_for_dialog();
    approve_signing_tracked_with_duration_using_guard(
        request,
        pid,
        cancel,
        work,
        preferences,
        fullscreen_guard::detect_fullscreen_game(),
    )
}

pub(crate) fn approve_signing_tracked_with_duration_using_guard(
    request: &SignArtifactRequest,
    pid: u32,
    cancel: &Arc<AtomicBool>,
    work: Option<WorkGuard>,
    preferences: UserPreferences,
    fullscreen_state: FullscreenGameState,
) -> eyre::Result<Option<ApprovalDuration>> {
    request.validate()?;
    if preferences.suppress_desktop_dialog_in_fullscreen && fullscreen_state.is_fullscreen() {
        tracing::info!(
            fullscreen_state = ?fullscreen_state,
            phone_available = false,
            "Suppressed desktop approval dialog during fullscreen application"
        );
        return Err(FailureKind::ApprovalUnavailable.into());
    }
    eyre::ensure!(
        super::interactive_desktop::is_current_interactive_default(),
        FailureKind::ApprovalUnavailable
    );
    let spec = build_signing_spec(request, pid)
        .with_cooldowns(preferences.approval_cooldowns)
        .with_tier_preferences(preferences);
    let outcome = super::approval_dialog::show_shared(&spec, pid, cancel, work, false, None)?;
    eyre::ensure!(
        outcome.preview.task_dialog_hresult >= 0,
        FailureKind::ApprovalUnavailable
    );
    match outcome.preview.disposition {
        ApprovalPreviewDisposition::ApprovedTest => {
            let duration = outcome
                .duration
                .validate_for_tier(
                    request.tier,
                    preferences.max_grant_duration_for_tier(request.tier),
                )
                .unwrap_or(ApprovalDuration::Once15m);
            Ok(Some(duration))
        }
        ApprovalPreviewDisposition::DeniedTest | ApprovalPreviewDisposition::Closed => Ok(None),
        ApprovalPreviewDisposition::Cancelled => Err(FailureKind::RequestCancelled.into()),
        ApprovalPreviewDisposition::TimedOut => Err(FailureKind::ApprovalTimedOut.into()),
        ApprovalPreviewDisposition::Unavailable => Err(FailureKind::ApprovalUnavailable.into()),
    }
}

pub(crate) fn build_signing_spec(request: &SignArtifactRequest, pid: u32) -> ApprovalDialogSpec {
    let mode = match request.tier {
        SensitivityTier::PrivilegedServiceUpdate => ApprovalDialogMode::ServiceUpdateSigning,
        SensitivityTier::AppCodeSigning | SensitivityTier::StandardSecret => {
            ApprovalDialogMode::AppSigning
        }
    };
    let mut rows = base_signing_rows(request, pid);
    if request.is_apk() {
        append_apk_signing_rows(&mut rows, request);
    }
    if let Some(url) = &request.timestamp_url {
        rows.push(ApprovalMetadataRow {
            label: "Timestamp".into(),
            value: url.clone(),
            monospace: true,
            emphasize: false,
        });
    }
    let window_title = match request.tier {
        SensitivityTier::PrivilegedServiceUpdate => {
            "teamy-broker Tier 1 privileged service update signing"
        }
        SensitivityTier::AppCodeSigning | SensitivityTier::StandardSecret => {
            "teamy-broker Tier 2 code signing approval"
        }
    };
    let headline = match request.tier {
        SensitivityTier::PrivilegedServiceUpdate => {
            format!("Sign privileged service update for {}?", request.target_app)
        }
        SensitivityTier::AppCodeSigning | SensitivityTier::StandardSecret => {
            if request.is_apk() {
                format!("Sign Android APK for {}?", request.target_app)
            } else {
                format!("Sign artifact for {}?", request.target_app)
            }
        }
    };
    let mode_notice = Some(request.tier.display_label().to_owned());
    ApprovalDialogSpec {
        mode,
        window_title: window_title.into(),
        mode_notice,
        headline,
        subtitle: ApprovalDuration::Once15m
            .subtitle_for_tier(request.tier)
            .into(),
        rows,
        initial_banner: None,
        approve_label: "Sign artifact".into(),
        deny_label: "Deny".into(),
        supply_label: "Send credential".into(),
        supply_hint: None,
        footer_note: "Raw signing keys stay inside teamy-broker. Closing, Esc, or timeout denies."
            .into(),
        show_supply_section: false,
        cooldowns: ApprovalCooldowns::default(),
        duration_options: ApprovalDuration::available_for_tier(
            request.tier,
            request.tier.hard_cap_secs(),
        ),
    }
}

fn base_signing_rows(request: &SignArtifactRequest, pid: u32) -> Vec<ApprovalMetadataRow> {
    vec![
        ApprovalMetadataRow {
            label: "Target".into(),
            value: request.target_app.clone(),
            monospace: false,
            emphasize: true,
        },
        ApprovalMetadataRow {
            label: "Caller".into(),
            value: format!("{} (PID {pid})", request.requesting_app),
            monospace: false,
            emphasize: false,
        },
        ApprovalMetadataRow {
            label: "Artifact".into(),
            value: request.artifact_path.clone(),
            monospace: true,
            emphasize: true,
        },
        ApprovalMetadataRow {
            label: "SHA-256".into(),
            value: request.expected_sha256.to_ascii_uppercase(),
            monospace: true,
            emphasize: false,
        },
        ApprovalMetadataRow {
            label: "Key ref".into(),
            value: request.pfx_secret_ref.clone(),
            monospace: true,
            emphasize: false,
        },
        ApprovalMetadataRow {
            label: "Account".into(),
            value: request.account.clone(),
            monospace: true,
            emphasize: false,
        },
        ApprovalMetadataRow {
            label: "Purpose".into(),
            value: request.purpose.clone(),
            monospace: false,
            emphasize: false,
        },
    ]
}

fn append_apk_signing_rows(rows: &mut Vec<ApprovalMetadataRow>, request: &SignArtifactRequest) {
    rows.push(ApprovalMetadataRow {
        label: "Format".into(),
        value: "Android APK (apksigner)".into(),
        monospace: false,
        emphasize: false,
    });
    if let Some(alias) = &request.apk_signing_alias {
        rows.push(ApprovalMetadataRow {
            label: "Key alias".into(),
            value: alias.clone(),
            monospace: true,
            emphasize: false,
        });
    }
    if let Some(expected_cert) = &request.apk_expected_signer_sha256 {
        rows.push(ApprovalMetadataRow {
            label: "Signer cert".into(),
            value: expected_cert.to_ascii_uppercase(),
            monospace: true,
            emphasize: false,
        });
    }
    if let Some(output) = &request.apk_output_path {
        rows.push(ApprovalMetadataRow {
            label: "Output APK".into(),
            value: output.clone(),
            monospace: true,
            emphasize: false,
        });
    }
}

pub(crate) fn credential_shared(
    request: &AcquireRequest,
    pid: u32,
    cancel: &Arc<AtomicBool>,
    work: Option<WorkGuard>,
    shared: Arc<SharedPreview>,
) -> eyre::Result<ApprovalPreviewResult> {
    let preferences = UserPreferences::load_for_dialog();
    credential_shared_inner(request, pid, cancel, work, Some(shared), preferences)
        .map(|outcome| outcome.preview)
}

fn credential_shared_inner(
    request: &AcquireRequest,
    pid: u32,
    cancel: &Arc<AtomicBool>,
    work: Option<WorkGuard>,
    shared: Option<Arc<SharedPreview>>,
    preferences: UserPreferences,
) -> eyre::Result<ApprovalDialogOutcome> {
    request.validate()?;
    let fixture = shared.as_ref().is_some_and(|item| item.synthetic_fixture());
    let allows_supply = shared.as_ref().is_some_and(|item| item.allows_supply());
    let spec = build_credential_spec(request, pid, fixture, allows_supply, shared.is_some())
        .with_cooldowns(preferences.approval_cooldowns)
        .with_max_grant_duration(preferences.max_grant_duration);
    super::approval_dialog::show_shared(&spec, pid, cancel, work, false, shared)
}

pub(crate) fn build_credential_spec(
    request: &AcquireRequest,
    pid: u32,
    fixture: bool,
    allows_supply: bool,
    shared_mode: bool,
) -> ApprovalDialogSpec {
    let storage = match &request.backend {
        Backend::Memory => "Memory".to_owned(),
        Backend::WindowsCredentialManager(target) => {
            format!("Windows Credential Manager ({target})")
        }
        Backend::WellKnownFile(path) => format!("DPAPI file ({path})"),
    };
    let rows = vec![
        ApprovalMetadataRow {
            label: "App".into(),
            value: format!("{} (PID {pid})", request.requesting_app),
            monospace: false,
            emphasize: true,
        },
        ApprovalMetadataRow {
            label: "Secret".into(),
            value: request.secret_ref.clone(),
            monospace: true,
            emphasize: true,
        },
        ApprovalMetadataRow {
            label: "Account".into(),
            value: request.account.clone(),
            monospace: true,
            emphasize: false,
        },
        ApprovalMetadataRow {
            label: "Destination".into(),
            value: request.destination.clone(),
            monospace: true,
            emphasize: false,
        },
        ApprovalMetadataRow {
            label: "Purpose".into(),
            value: request.purpose.clone(),
            monospace: false,
            emphasize: false,
        },
        ApprovalMetadataRow {
            label: "Storage".into(),
            value: storage,
            monospace: false,
            emphasize: false,
        },
    ];

    if fixture {
        ApprovalDialogSpec {
            mode: ApprovalDialogMode::SyntheticFixture,
            window_title: "teamy-broker item approval (test fixture)".into(),
            mode_notice: Some("Test fixture — no vault read".into()),
            headline: "Approve synthetic fixture?".into(),
            subtitle: "No 1Password call or vault read occurs.".into(),
            rows,
            initial_banner: None,
            approve_label: "Use fixture provider".into(),
            deny_label: "Deny".into(),
            supply_label: "Send credential".into(),
            supply_hint: Some("Fixture accepts teamy-fixture-input-v1 only.".into()),
            footer_note: "Esc closes desktop only. Deny cancels both devices.".into(),
            show_supply_section: allows_supply,
            cooldowns: ApprovalCooldowns::default(),
            duration_options: Vec::new(),
        }
    } else {
        ApprovalDialogSpec {
            mode: ApprovalDialogMode::Credential,
            window_title: "teamy-broker item approval".into(),
            mode_notice: None,
            headline: format!("Allow {} to read this secret?", request.requesting_app),
            subtitle: ApprovalDuration::Once15m.subtitle().into(),
            rows,
            initial_banner: None,
            approve_label: "Use desktop 1Password".into(),
            deny_label: "Deny".into(),
            supply_label: "Send credential".into(),
            supply_hint: None,
            footer_note: if shared_mode {
                "Esc closes desktop only. Deny cancels both devices.".into()
            } else {
                "Closing, Esc, or timeout denies.".into()
            },
            show_supply_section: allows_supply,
            cooldowns: ApprovalCooldowns::default(),
            duration_options: ApprovalDuration::ALL.to_vec(),
        }
    }
}

pub(crate) fn build_preview_spec(pid: u32) -> ApprovalDialogSpec {
    ApprovalDialogSpec {
        mode: ApprovalDialogMode::PreviewDummy,
        window_title: "teamy-broker approval preview".into(),
        mode_notice: Some("Test preview — no vault access".into()),
        headline: "Test approval window visibility".into(),
        subtitle: "No secret, 1Password call, or lease is involved.".into(),
        rows: vec![
            ApprovalMetadataRow {
                label: "Client".into(),
                value: format!("PID {pid}"),
                monospace: true,
                emphasize: false,
            },
            ApprovalMetadataRow {
                label: "Action".into(),
                value:
                    "Choose Deny test to confirm you saw this window (Approve test is also safe)."
                        .into(),
                monospace: false,
                emphasize: false,
            },
        ],
        initial_banner: None,
        approve_label: "Approve test".into(),
        deny_label: "Deny test".into(),
        supply_label: "Send credential".into(),
        supply_hint: None,
        footer_note: "Esc closes desktop only. Deny test closes all devices.".into(),
        show_supply_section: false,
        cooldowns: ApprovalCooldowns::default(),
        duration_options: Vec::new(),
    }
}

/// Fixed harmless presentation; neither this function nor its caller acquires a credential.
pub(crate) fn preview_shared(
    pid: u32,
    cancel: &Arc<AtomicBool>,
    work: WorkGuard,
    shared: Arc<SharedPreview>,
) -> eyre::Result<ApprovalPreviewResult> {
    let cooldowns = UserPreferences::load_for_dialog().approval_cooldowns;
    let spec = build_preview_spec(pid).with_cooldowns(cooldowns);
    super::approval_dialog::show_shared(&spec, pid, cancel, Some(work), true, Some(shared))
        .map(|outcome| outcome.preview)
}

pub(crate) fn suppressed_preview_result(
    pid: u32,
    started_unix_ms: u64,
    disposition: ApprovalPreviewDisposition,
) -> eyre::Result<ApprovalPreviewResult> {
    let (broker_executable, broker_sha256) = super::approval_preview_identity::executable();
    // SAFETY: obtains this process's public numeric PID.
    let broker_pid = unsafe { GetCurrentProcessId() };
    let mut startup = STARTUPINFOW::default();
    // SAFETY: initialized writable structure receives only this process's startup metadata.
    unsafe { GetStartupInfoW(&raw mut startup) };
    Ok(ApprovalPreviewResult {
        disposition,
        started_unix_ms,
        finished_unix_ms: wire::unix_ms()?,
        broker_pid,
        connected_client_pid: pid,
        broker_executable,
        broker_sha256,
        task_dialog_hresult: 0,
        selected_button: 0,
        startup_flags: startup.dwFlags,
        startup_show_window: startup.wShowWindow,
        presentation: None,
        attention: None,
        events: Vec::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    use std::time::Instant;

    fn sample_request() -> AcquireRequest {
        AcquireRequest {
            account: "Synthetic".into(),
            secret_ref: "op://Synthetic/Example/token".into(),
            requesting_app: "synthetic-app".into(),
            purpose: "verify fullscreen suppression".into(),
            destination: "https://api.example.invalid/v1".into(),
            backend: Backend::Memory,
        }
    }

    fn sample_sign_request() -> SignArtifactRequest {
        SignArtifactRequest {
            tier: SensitivityTier::AppCodeSigning,
            target_app: "synthetic-app".into(),
            requesting_app: "synthetic-cli".into(),
            purpose: "verify fullscreen signing suppression".into(),
            artifact_path: r"C:\Temp\synthetic.exe".into(),
            expected_sha256: "a".repeat(64),
            account: "Synthetic".into(),
            pfx_secret_ref: "op://Synthetic/Signing/pfx_base64".into(),
            passphrase_secret_ref: "op://Synthetic/Signing/pfx_passphrase".into(),
            timestamp_url: None,
            apk_output_path: None,
            apk_signing_alias: None,
            apk_expected_signer_sha256: None,
        }
    }

    #[test]
    fn desktop_only_credential_and_signing_bail_immediately_during_fullscreen() {
        let cancel = Arc::new(AtomicBool::new(false));
        let prefs = UserPreferences::default();
        assert!(prefs.suppress_desktop_dialog_in_fullscreen);

        for state in [
            FullscreenGameState::ExclusiveFullscreen,
            FullscreenGameState::BorderlessFullscreen,
            FullscreenGameState::BusyOrPresentation,
        ] {
            let started = Instant::now();
            let err = approve_tracked_with_duration_using_guard(
                &sample_request(),
                4242,
                &cancel,
                None,
                prefs,
                state,
            )
            .unwrap_err();
            assert_eq!(
                err.downcast_ref::<FailureKind>(),
                Some(&FailureKind::ApprovalUnavailable)
            );
            assert!(
                started.elapsed() < Duration::from_secs(2),
                "fullscreen suppression must fail immediately without waiting for timeout"
            );

            let sign_started = Instant::now();
            let sign_err = approve_signing_tracked_with_duration_using_guard(
                &sample_sign_request(),
                4242,
                &cancel,
                None,
                prefs,
                state,
            )
            .unwrap_err();
            assert_eq!(
                sign_err.downcast_ref::<FailureKind>(),
                Some(&FailureKind::ApprovalUnavailable)
            );
            assert!(sign_started.elapsed() < Duration::from_secs(2));
        }
    }
}
