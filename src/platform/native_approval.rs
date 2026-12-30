use super::approval_dialog_model::ApprovalDialogMode;
use super::approval_dialog_model::ApprovalDialogSpec;
use super::approval_dialog_model::ApprovalMetadataRow;
use super::approval_dialog_outcome::ApprovalDialogOutcome;
use super::caller_process_tree::CallerProcessTree;
use super::fullscreen_guard;
use super::fullscreen_guard::FullscreenGameState;
use crate::broker::approval_deadline::ApprovalDeadline;
use crate::broker::grants::ApprovalDuration;
use crate::broker::op_display_names::OpDisplayNames;
use crate::broker::preferences::ApprovalCooldowns;
use crate::broker::preferences::UserPreferences;
use crate::broker::shared_preview::SharedPreview;
use crate::broker::signing_profile::SigningProfile;
use crate::broker::work_guard::WorkGuard;
use crate::protocol::AcquireRequest;
use crate::protocol::ApprovalPreviewDisposition;
use crate::protocol::ApprovalPreviewResult;
use crate::protocol::Backend;
use crate::protocol::FailureKind;
use crate::protocol::SensitivityTier;
use crate::protocol::SignArtifactRequest;
use crate::protocol::SignTlsRequest;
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
    let caller_tree = CallerProcessTree::capture(pid);
    approve_tracked_with_duration_and_caller(request, pid, &caller_tree, cancel, work)
}

pub(crate) fn approve_tracked_with_duration_and_caller(
    request: &AcquireRequest,
    pid: u32,
    caller_tree: &CallerProcessTree,
    cancel: &Arc<AtomicBool>,
    work: Option<WorkGuard>,
) -> eyre::Result<Option<ApprovalDuration>> {
    let preferences = UserPreferences::load_for_dialog();
    approve_tracked_with_duration_using_guard(
        request,
        pid,
        caller_tree,
        cancel,
        work,
        preferences,
        fullscreen_guard::detect_fullscreen_game(),
    )
}

pub(crate) fn approve_tracked_with_duration_using_guard(
    request: &AcquireRequest,
    pid: u32,
    caller_tree: &CallerProcessTree,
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
    let outcome =
        credential_shared_inner(request, pid, caller_tree, cancel, work, None, preferences)?;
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

pub(crate) fn approve_signing_tracked_with_duration_and_caller(
    request: &SignArtifactRequest,
    pid: u32,
    caller_tree: &CallerProcessTree,
    cancel: &Arc<AtomicBool>,
    work: Option<WorkGuard>,
) -> eyre::Result<Option<ApprovalDuration>> {
    let preferences = UserPreferences::load_for_dialog();
    approve_signing_tracked_with_duration_using_guard(
        request,
        pid,
        caller_tree,
        cancel,
        work,
        preferences,
        fullscreen_guard::detect_fullscreen_game(),
    )
}

#[expect(
    clippy::too_many_arguments,
    reason = "Explicitly passes request, OS-verified caller chain, preferences, shared mode, and authoritative deadline"
)]
pub(crate) fn show_signing_dialog_with_caller(
    request: &SignArtifactRequest,
    pid: u32,
    caller_tree: &CallerProcessTree,
    cancel: &Arc<AtomicBool>,
    work: Option<WorkGuard>,
    preferences: UserPreferences,
    shared_mode: bool,
    authoritative_deadline: Option<Arc<ApprovalDeadline>>,
) -> eyre::Result<ApprovalDialogOutcome> {
    request.validate()?;
    eyre::ensure!(
        super::interactive_desktop::is_current_interactive_default(),
        FailureKind::ApprovalUnavailable
    );
    let profile = SigningProfile::load_for_dialog();
    let display_names = OpDisplayNames::load_for_dialog();
    let mut spec = build_signing_spec_with_context(
        request,
        pid,
        caller_tree,
        profile.as_ref(),
        &display_names,
    )
    .with_cooldowns(preferences.approval_cooldowns)
    .with_tier_preferences(preferences);
    if shared_mode {
        spec.footer_note =
            "Raw signing keys stay inside teamy-broker. Esc closes desktop only. Deny cancels both devices."
                .into();
    }
    super::approval_dialog::show_shared(
        &spec,
        pid,
        cancel,
        work,
        false,
        None,
        authoritative_deadline,
    )
}

pub(crate) fn approve_signing_tracked_with_duration_using_guard(
    request: &SignArtifactRequest,
    pid: u32,
    caller_tree: &CallerProcessTree,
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
    let outcome = show_signing_dialog_with_caller(
        request,
        pid,
        caller_tree,
        cancel,
        work,
        preferences,
        false,
        None,
    )?;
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

pub(crate) fn approve_tls_signing_tracked_with_caller(
    request: &SignTlsRequest,
    pid: u32,
    caller_tree: &CallerProcessTree,
    cancel: &Arc<AtomicBool>,
    work: Option<WorkGuard>,
) -> eyre::Result<bool> {
    let preferences = UserPreferences::load_for_dialog();
    approve_tls_signing_tracked_using_guard(
        request,
        pid,
        caller_tree,
        cancel,
        work,
        preferences,
        fullscreen_guard::detect_fullscreen_game(),
    )
}

#[expect(
    clippy::too_many_arguments,
    reason = "Explicitly passes TLS request, OS-verified caller chain, preferences, shared mode, and authoritative deadline"
)]
pub(crate) fn show_tls_signing_dialog_with_caller(
    request: &SignTlsRequest,
    pid: u32,
    caller_tree: &CallerProcessTree,
    cancel: &Arc<AtomicBool>,
    work: Option<WorkGuard>,
    preferences: UserPreferences,
    shared_mode: bool,
    authoritative_deadline: Option<Arc<ApprovalDeadline>>,
) -> eyre::Result<ApprovalDialogOutcome> {
    request.validate()?;
    eyre::ensure!(
        super::interactive_desktop::is_current_interactive_default(),
        FailureKind::ApprovalUnavailable
    );
    let profile = SigningProfile::load_for_dialog();
    let display_names = OpDisplayNames::load_for_dialog();
    let mut spec = build_tls_signing_spec_with_context(
        request,
        pid,
        caller_tree,
        profile.as_ref(),
        &display_names,
    )
    .with_cooldowns(preferences.approval_cooldowns);
    if shared_mode {
        spec.footer_note =
            "Root CA private key stays inside teamy-broker. Esc closes desktop only. Deny cancels both devices."
                .into();
    }
    super::approval_dialog::show_shared(
        &spec,
        pid,
        cancel,
        work,
        false,
        None,
        authoritative_deadline,
    )
}

pub(crate) fn approve_tls_signing_tracked_using_guard(
    request: &SignTlsRequest,
    pid: u32,
    caller_tree: &CallerProcessTree,
    cancel: &Arc<AtomicBool>,
    work: Option<WorkGuard>,
    preferences: UserPreferences,
    fullscreen_state: FullscreenGameState,
) -> eyre::Result<bool> {
    request.validate()?;
    if preferences.suppress_desktop_dialog_in_fullscreen && fullscreen_state.is_fullscreen() {
        tracing::info!(
            fullscreen_state = ?fullscreen_state,
            phone_available = false,
            "Suppressed desktop TLS signing dialog during fullscreen application"
        );
        return Err(FailureKind::ApprovalUnavailable.into());
    }
    let outcome = show_tls_signing_dialog_with_caller(
        request,
        pid,
        caller_tree,
        cancel,
        work,
        preferences,
        false,
        None,
    )?;
    eyre::ensure!(
        outcome.preview.task_dialog_hresult >= 0,
        FailureKind::ApprovalUnavailable
    );
    match outcome.preview.disposition {
        ApprovalPreviewDisposition::ApprovedTest => Ok(true),
        ApprovalPreviewDisposition::DeniedTest | ApprovalPreviewDisposition::Closed => Ok(false),
        ApprovalPreviewDisposition::Cancelled => Err(FailureKind::RequestCancelled.into()),
        ApprovalPreviewDisposition::TimedOut => Err(FailureKind::ApprovalTimedOut.into()),
        ApprovalPreviewDisposition::Unavailable => Err(FailureKind::ApprovalUnavailable.into()),
    }
}

pub(crate) fn resolve_friendly_reference(
    reference: &str,
    profile: Option<&SigningProfile>,
    display_names: &OpDisplayNames,
) -> Option<String> {
    if let Some(label) = profile.and_then(|item| item.label_for_reference(reference)) {
        return Some(OpDisplayNames::format_labeled_reference(label, reference));
    }
    display_names.resolve_reference(reference)
}

fn build_reference_row(
    label: &str,
    reference: &str,
    profile: Option<&SigningProfile>,
    display_names: &OpDisplayNames,
    emphasize: bool,
) -> ApprovalMetadataRow {
    if let Some(friendly) = resolve_friendly_reference(reference, profile, display_names) {
        ApprovalMetadataRow {
            label: label.into(),
            value: format!("{friendly}\n{reference}"),
            masked_value: Some(friendly),
            monospace: true,
            emphasize,
        }
    } else {
        ApprovalMetadataRow {
            label: label.into(),
            value: reference.into(),
            masked_value: None,
            monospace: true,
            emphasize,
        }
    }
}

fn build_account_row(account: &str) -> ApprovalMetadataRow {
    ApprovalMetadataRow {
        label: "Account".into(),
        value: account.into(),
        masked_value: Some("Hidden (1Password account)".into()),
        monospace: true,
        emphasize: false,
    }
}

#[cfg(test)]
pub(crate) fn build_signing_spec(request: &SignArtifactRequest, pid: u32) -> ApprovalDialogSpec {
    build_signing_spec_with_context(
        request,
        pid,
        &CallerProcessTree::empty(),
        None,
        &OpDisplayNames::default(),
    )
}

pub(crate) fn build_signing_spec_with_context(
    request: &SignArtifactRequest,
    pid: u32,
    caller_tree: &CallerProcessTree,
    profile: Option<&SigningProfile>,
    display_names: &OpDisplayNames,
) -> ApprovalDialogSpec {
    let mode = match request.tier {
        SensitivityTier::PrivilegedServiceUpdate => ApprovalDialogMode::ServiceUpdateSigning,
        SensitivityTier::LocalTlsCertificate => ApprovalDialogMode::LocalTlsCertificate,
        SensitivityTier::AppCodeSigning | SensitivityTier::StandardSecret => {
            ApprovalDialogMode::AppSigning
        }
    };
    let mut rows = base_signing_rows(request, pid, caller_tree, profile, display_names);
    if request.is_apk() {
        append_apk_signing_rows(&mut rows, request);
    }
    if let Some(url) = &request.timestamp_url {
        rows.push(ApprovalMetadataRow {
            label: "Timestamp".into(),
            value: url.clone(),
            masked_value: None,
            monospace: true,
            emphasize: false,
        });
    }
    let window_title = match request.tier {
        SensitivityTier::PrivilegedServiceUpdate => {
            "teamy-broker Tier 1 privileged service update signing"
        }
        SensitivityTier::LocalTlsCertificate => {
            "teamy-broker Local TLS Certificate (Root CA) approval"
        }
        SensitivityTier::AppCodeSigning | SensitivityTier::StandardSecret => {
            "teamy-broker Tier 2 code signing approval"
        }
    };
    let headline = match request.tier {
        SensitivityTier::PrivilegedServiceUpdate => {
            format!("Sign privileged service update for {}?", request.target_app)
        }
        SensitivityTier::LocalTlsCertificate => {
            format!("Issue local TLS certificate for {}?", request.target_app)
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

fn base_signing_rows(
    request: &SignArtifactRequest,
    pid: u32,
    caller_tree: &CallerProcessTree,
    profile: Option<&SigningProfile>,
    display_names: &OpDisplayNames,
) -> Vec<ApprovalMetadataRow> {
    let mut rows = vec![
        ApprovalMetadataRow {
            label: "Target".into(),
            value: request.target_app.clone(),
            masked_value: None,
            monospace: false,
            emphasize: true,
        },
        ApprovalMetadataRow {
            label: "Caller".into(),
            value: format!("{} (PID {pid})", request.requesting_app),
            masked_value: None,
            monospace: false,
            emphasize: false,
        },
    ];
    if let Some(chain) = caller_tree.format_chain() {
        rows.push(ApprovalMetadataRow {
            label: "Caller chain".into(),
            value: chain,
            masked_value: None,
            monospace: false,
            emphasize: false,
        });
    }
    rows.extend([
        ApprovalMetadataRow {
            label: "Artifact".into(),
            value: request.artifact_path.clone(),
            masked_value: None,
            monospace: true,
            emphasize: true,
        },
        ApprovalMetadataRow {
            label: "SHA-256".into(),
            value: request.expected_sha256.to_ascii_uppercase(),
            masked_value: None,
            monospace: true,
            emphasize: false,
        },
        build_reference_row(
            "Key ref",
            &request.pfx_secret_ref,
            profile,
            display_names,
            false,
        ),
        build_account_row(&request.account),
        ApprovalMetadataRow {
            label: "Purpose".into(),
            value: request.purpose.clone(),
            masked_value: None,
            monospace: false,
            emphasize: false,
        },
    ]);
    rows
}

fn append_apk_signing_rows(rows: &mut Vec<ApprovalMetadataRow>, request: &SignArtifactRequest) {
    rows.push(ApprovalMetadataRow {
        label: "Format".into(),
        value: "Android APK (apksigner)".into(),
        masked_value: None,
        monospace: false,
        emphasize: false,
    });
    if let Some(alias) = &request.apk_signing_alias {
        rows.push(ApprovalMetadataRow {
            label: "Key alias".into(),
            value: alias.clone(),
            masked_value: None,
            monospace: true,
            emphasize: false,
        });
    }
    if let Some(expected_cert) = &request.apk_expected_signer_sha256 {
        rows.push(ApprovalMetadataRow {
            label: "Signer cert".into(),
            value: expected_cert.to_ascii_uppercase(),
            masked_value: None,
            monospace: true,
            emphasize: false,
        });
    }
    if let Some(output) = &request.apk_output_path {
        rows.push(ApprovalMetadataRow {
            label: "Output APK".into(),
            value: output.clone(),
            masked_value: None,
            monospace: true,
            emphasize: false,
        });
    }
}

fn plain_metadata_row(
    label: &str,
    value: impl Into<String>,
    monospace: bool,
    emphasize: bool,
) -> ApprovalMetadataRow {
    ApprovalMetadataRow {
        label: label.into(),
        value: value.into(),
        masked_value: None,
        monospace,
        emphasize,
    }
}

pub(crate) fn build_tls_signing_spec_with_context(
    request: &SignTlsRequest,
    pid: u32,
    caller_tree: &CallerProcessTree,
    profile: Option<&SigningProfile>,
    display_names: &OpDisplayNames,
) -> ApprovalDialogSpec {
    let expected_ca = request
        .expected_ca_sha256
        .as_ref()
        .map_or_else(|| "Not pinned".to_owned(), |sha| sha.to_ascii_uppercase());
    let mut rows = vec![
        plain_metadata_row("Target", &request.target_app, false, true),
        plain_metadata_row("Common Name", &request.common_name, true, true),
        plain_metadata_row("SANs", request.formatted_sans_summary(), true, false),
        plain_metadata_row(
            "Validity",
            format!("{} days", request.validity_days),
            false,
            false,
        ),
        plain_metadata_row("Cert output", &request.cert_out_path, true, false),
        plain_metadata_row("Key output", &request.key_out_path, true, false),
        plain_metadata_row(
            "Expected Root CA",
            expected_ca,
            request.expected_ca_sha256.is_some(),
            false,
        ),
        build_reference_row(
            "Root CA key",
            &request.ca_pfx_secret_ref,
            profile,
            display_names,
            false,
        ),
        plain_metadata_row(
            "Caller",
            format!("{} (PID {pid})", request.requesting_app),
            false,
            false,
        ),
    ];
    if let Some(chain) = caller_tree.format_chain() {
        rows.push(plain_metadata_row("Caller chain", chain, false, false));
    }
    rows.extend([
        build_account_row(&request.account),
        plain_metadata_row("Purpose", &request.purpose, false, false),
    ]);

    ApprovalDialogSpec {
        mode: ApprovalDialogMode::LocalTlsCertificate,
        window_title: "teamy-broker Local TLS Certificate (Root CA) approval".into(),
        mode_notice: Some(
            SensitivityTier::LocalTlsCertificate
                .display_label()
                .to_owned(),
        ),
        headline: format!("Issue local TLS certificate for {}?", request.target_app),
        subtitle: ApprovalDuration::Once15m
            .subtitle_for_tier(SensitivityTier::LocalTlsCertificate)
            .into(),
        rows,
        initial_banner: None,
        approve_label: "Issue TLS certificate".into(),
        deny_label: "Deny".into(),
        supply_label: "Send credential".into(),
        supply_hint: None,
        footer_note:
            "Root CA private key stays inside teamy-broker. Closing, Esc, or timeout denies.".into(),
        show_supply_section: false,
        cooldowns: ApprovalCooldowns::default(),
        // Strictly single-use: never offer remembered duration grants for Root CA TLS issuance.
        duration_options: Vec::new(),
    }
}

pub(crate) fn credential_shared_with_caller(
    request: &AcquireRequest,
    pid: u32,
    caller_tree: &CallerProcessTree,
    cancel: &Arc<AtomicBool>,
    work: Option<WorkGuard>,
    shared: Arc<SharedPreview>,
) -> eyre::Result<ApprovalPreviewResult> {
    let preferences = UserPreferences::load_for_dialog();
    credential_shared_inner(
        request,
        pid,
        caller_tree,
        cancel,
        work,
        Some(shared),
        preferences,
    )
    .map(|outcome| outcome.preview)
}

fn credential_shared_inner(
    request: &AcquireRequest,
    pid: u32,
    caller_tree: &CallerProcessTree,
    cancel: &Arc<AtomicBool>,
    work: Option<WorkGuard>,
    shared: Option<Arc<SharedPreview>>,
    preferences: UserPreferences,
) -> eyre::Result<ApprovalDialogOutcome> {
    request.validate()?;
    let fixture = shared.as_ref().is_some_and(|item| item.synthetic_fixture());
    let allows_supply = shared.as_ref().is_some_and(|item| item.allows_supply());
    let profile = SigningProfile::load_for_dialog();
    let display_names = OpDisplayNames::load_for_dialog();
    let spec = build_credential_spec_with_context(
        request,
        pid,
        caller_tree,
        profile.as_ref(),
        &display_names,
        fixture,
        allows_supply,
        shared.is_some(),
    )
    .with_cooldowns(preferences.approval_cooldowns)
    .with_max_grant_duration(preferences.max_grant_duration);
    super::approval_dialog::show_shared(&spec, pid, cancel, work, false, shared, None)
}

#[cfg(test)]
pub(crate) fn build_credential_spec(
    request: &AcquireRequest,
    pid: u32,
    fixture: bool,
    allows_supply: bool,
    shared_mode: bool,
) -> ApprovalDialogSpec {
    build_credential_spec_with_context(
        request,
        pid,
        &CallerProcessTree::empty(),
        None,
        &OpDisplayNames::default(),
        fixture,
        allows_supply,
        shared_mode,
    )
}

#[expect(
    clippy::too_many_arguments,
    reason = "Explicitly passes request, OS-verified caller chain, display-name context, and dialog mode flags"
)]
pub(crate) fn build_credential_spec_with_context(
    request: &AcquireRequest,
    pid: u32,
    caller_tree: &CallerProcessTree,
    profile: Option<&SigningProfile>,
    display_names: &OpDisplayNames,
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
    let mut rows = vec![ApprovalMetadataRow {
        label: "App".into(),
        value: format!("{} (PID {pid})", request.requesting_app),
        masked_value: None,
        monospace: false,
        emphasize: true,
    }];
    if let Some(chain) = caller_tree.format_chain() {
        rows.push(ApprovalMetadataRow {
            label: "Caller chain".into(),
            value: chain,
            masked_value: None,
            monospace: false,
            emphasize: false,
        });
    }
    rows.extend([
        build_reference_row("Secret", &request.secret_ref, profile, display_names, true),
        build_account_row(&request.account),
        ApprovalMetadataRow {
            label: "Destination".into(),
            value: request.destination.clone(),
            masked_value: None,
            monospace: true,
            emphasize: false,
        },
        ApprovalMetadataRow {
            label: "Purpose".into(),
            value: request.purpose.clone(),
            masked_value: None,
            monospace: false,
            emphasize: false,
        },
        ApprovalMetadataRow {
            label: "Storage".into(),
            value: storage,
            masked_value: None,
            monospace: false,
            emphasize: false,
        },
    ]);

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

#[cfg(test)]
pub(crate) fn build_preview_spec(pid: u32) -> ApprovalDialogSpec {
    build_preview_spec_with_caller(pid, &CallerProcessTree::empty())
}

pub(crate) fn build_preview_spec_with_caller(
    pid: u32,
    caller_tree: &CallerProcessTree,
) -> ApprovalDialogSpec {
    let mut rows = vec![ApprovalMetadataRow {
        label: "Client".into(),
        value: format!("PID {pid}"),
        masked_value: None,
        monospace: true,
        emphasize: false,
    }];
    if let Some(chain) = caller_tree.format_chain() {
        rows.push(ApprovalMetadataRow {
            label: "Caller chain".into(),
            value: chain,
            masked_value: None,
            monospace: false,
            emphasize: false,
        });
    }
    rows.push(ApprovalMetadataRow {
        label: "Action".into(),
        value: "Choose Deny test to confirm you saw this window (Approve test is also safe)."
            .into(),
        masked_value: None,
        monospace: false,
        emphasize: false,
    });
    ApprovalDialogSpec {
        mode: ApprovalDialogMode::PreviewDummy,
        window_title: "teamy-broker approval preview".into(),
        mode_notice: Some("Test preview — no vault access".into()),
        headline: "Test approval window visibility".into(),
        subtitle: "No secret, 1Password call, or lease is involved.".into(),
        rows,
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
pub(crate) fn preview_shared_with_caller(
    pid: u32,
    caller_tree: &CallerProcessTree,
    cancel: &Arc<AtomicBool>,
    work: WorkGuard,
    shared: Arc<SharedPreview>,
) -> eyre::Result<ApprovalPreviewResult> {
    let cooldowns = UserPreferences::load_for_dialog().approval_cooldowns;
    let spec = build_preview_spec_with_caller(pid, caller_tree).with_cooldowns(cooldowns);
    super::approval_dialog::show_shared(&spec, pid, cancel, Some(work), true, Some(shared), None)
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

    fn sample_tls_request() -> SignTlsRequest {
        SignTlsRequest {
            account: "Synthetic".into(),
            ca_pfx_secret_ref: "op://Synthetic/RootCA/pfx_base64".into(),
            ca_passphrase_secret_ref: "op://Synthetic/RootCA/pfx_passphrase".into(),
            expected_ca_sha256: Some("b".repeat(64)),
            cert_out_path: r"C:\Temp\localhost.crt".into(),
            key_out_path: r"C:\Temp\localhost.key".into(),
            common_name: "localhost".into(),
            dns_names: vec!["localhost".into()],
            ip_addresses: vec!["127.0.0.1".into(), "::1".into()],
            validity_days: 395,
            target_app: "teamy-downloader".into(),
            purpose: "verify fullscreen local TLS suppression".into(),
            requesting_app: "teamy-broker-cli".into(),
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
                &CallerProcessTree::empty(),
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
                &CallerProcessTree::empty(),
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

            let tls_started = Instant::now();
            let tls_err = approve_tls_signing_tracked_using_guard(
                &sample_tls_request(),
                4242,
                &CallerProcessTree::empty(),
                &cancel,
                None,
                prefs,
                state,
            )
            .unwrap_err();
            assert_eq!(
                tls_err.downcast_ref::<FailureKind>(),
                Some(&FailureKind::ApprovalUnavailable)
            );
            assert!(tls_started.elapsed() < Duration::from_secs(2));
        }
    }

    #[test]
    fn signing_spec_masks_account_includes_caller_chain_and_resolves_profile_label() {
        use crate::platform::caller_process_node::CallerProcessNode;

        let caller_tree = CallerProcessTree {
            nodes: vec![
                CallerProcessNode {
                    pid: 4120,
                    name: "explorer.exe".into(),
                },
                CallerProcessNode {
                    pid: 19844,
                    name: "Antigravity.exe".into(),
                },
                CallerProcessNode {
                    pid: 42718,
                    name: "teamy-broker.exe".into(),
                },
            ],
        };
        let profile = SigningProfile {
            app_signing_pfx_ref: Some("op://Synthetic/AppSigning/pfx_base64".into()),
            app_signing_label: Some("teamy-software / Teamy App & Script Signing".into()),
            ..SigningProfile::default()
        };
        let names = OpDisplayNames::default();

        let mut sign_req = sample_sign_request();
        sign_req.pfx_secret_ref = "op://Synthetic/AppSigning/pfx_base64".into();
        let sign_spec =
            build_signing_spec_with_context(&sign_req, 42718, &caller_tree, Some(&profile), &names);
        let chain_row = sign_spec
            .rows
            .iter()
            .find(|r| r.label == "Caller chain")
            .expect("caller chain row expected");
        assert_eq!(
            chain_row.value,
            "explorer.exe \u{203a} Antigravity.exe \u{203a} teamy-broker.exe (PID 42718)"
        );
        let key_row = sign_spec
            .rows
            .iter()
            .find(|r| r.label == "Key ref")
            .expect("key ref row expected");
        assert_eq!(
            key_row.display_text(false),
            "teamy-software / Teamy App & Script Signing (pfx_base64)"
        );
        assert!(
            key_row
                .display_text(true)
                .contains("op://Synthetic/AppSigning/pfx_base64")
        );
        let account_row = sign_spec
            .rows
            .iter()
            .find(|r| r.label == "Account")
            .expect("account row expected");
        assert_eq!(
            account_row.display_text(false),
            "Hidden (1Password account)"
        );
        assert_eq!(account_row.display_text(true), "Synthetic");
    }

    #[test]
    fn credential_spec_masks_account_includes_caller_chain_and_resolves_op_display_names() {
        use crate::platform::caller_process_node::CallerProcessNode;

        let caller_tree = CallerProcessTree {
            nodes: vec![
                CallerProcessNode {
                    pid: 4120,
                    name: "explorer.exe".into(),
                },
                CallerProcessNode {
                    pid: 42718,
                    name: "teamy-broker.exe".into(),
                },
            ],
        };
        let mut names = OpDisplayNames::default();
        names
            .vaults
            .insert("Synthetic".into(), "teamy-software".into());
        names
            .items
            .insert("Synthetic/Example".into(), "Synthetic API Token".into());

        let mut cred_req = sample_request();
        cred_req.secret_ref = "op://Synthetic/Example/token".into();
        let cred_spec = build_credential_spec_with_context(
            &cred_req,
            42718,
            &caller_tree,
            None,
            &names,
            false,
            false,
            false,
        );
        let chain_row = cred_spec
            .rows
            .iter()
            .find(|r| r.label == "Caller chain")
            .expect("caller chain row expected");
        assert_eq!(
            chain_row.value,
            "explorer.exe \u{203a} teamy-broker.exe (PID 42718)"
        );
        let secret_row = cred_spec
            .rows
            .iter()
            .find(|r| r.label == "Secret")
            .expect("secret row expected");
        assert_eq!(
            secret_row.display_text(false),
            "teamy-software / Synthetic API Token (token)"
        );
        assert!(
            secret_row
                .display_text(true)
                .contains("op://Synthetic/Example/token")
        );
        let cred_account = cred_spec
            .rows
            .iter()
            .find(|r| r.label == "Account")
            .expect("account row expected");
        assert_eq!(
            cred_account.display_text(false),
            "Hidden (1Password account)"
        );
        assert_eq!(cred_account.display_text(true), "Synthetic");
    }

    #[test]
    fn tls_signing_spec_enforces_single_use_displays_sans_outputs_and_resolves_root_ca_label() {
        use crate::platform::caller_process_node::CallerProcessNode;

        let caller_tree = CallerProcessTree {
            nodes: vec![
                CallerProcessNode {
                    pid: 4120,
                    name: "explorer.exe".into(),
                },
                CallerProcessNode {
                    pid: 42718,
                    name: "teamy-broker.exe".into(),
                },
            ],
        };
        let profile = SigningProfile {
            root_ca_pfx_ref: Some("op://Synthetic/RootCA/pfx_base64".into()),
            root_ca_label: Some("teamy-software / Teamy Root CA".into()),
            ..SigningProfile::default()
        };
        let spec = build_tls_signing_spec_with_context(
            &sample_tls_request(),
            42718,
            &caller_tree,
            Some(&profile),
            &OpDisplayNames::default(),
        );
        let row = |label: &str| {
            spec.rows
                .iter()
                .find(|item| item.label == label)
                .unwrap_or_else(|| panic!("expected row {label}"))
        };

        assert_eq!(spec.mode, ApprovalDialogMode::LocalTlsCertificate);
        assert_eq!(spec.duration_options, Vec::<ApprovalDuration>::new());
        assert_eq!(
            spec.mode_notice.as_deref(),
            Some("Local TLS Certificate (Root CA)")
        );
        assert_eq!(row("Common Name").value, "localhost");
        assert_eq!(row("SANs").value, "DNS:localhost, IP:127.0.0.1, IP:::1");
        assert_eq!(row("Validity").value, "395 days");
        assert_eq!(row("Cert output").value, r"C:\Temp\localhost.crt");
        assert_eq!(row("Key output").value, r"C:\Temp\localhost.key");
        assert_eq!(row("Expected Root CA").value, "B".repeat(64));
        assert_eq!(
            row("Root CA key").display_text(false),
            "teamy-software / Teamy Root CA (pfx_base64)"
        );
        assert!(
            row("Root CA key")
                .display_text(true)
                .contains("op://Synthetic/RootCA/pfx_base64")
        );
        assert_eq!(
            row("Caller chain").value,
            "explorer.exe \u{203a} teamy-broker.exe (PID 42718)"
        );
        assert_eq!(
            row("Account").display_text(false),
            "Hidden (1Password account)"
        );
        assert_eq!(row("Account").display_text(true), "Synthetic");
    }
}
