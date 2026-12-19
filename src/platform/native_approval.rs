use super::approval_dialog_model::ApprovalDialogMode;
use super::approval_dialog_model::ApprovalDialogSpec;
use super::approval_dialog_model::ApprovalMetadataRow;
use crate::broker::preferences::ApprovalCooldowns;
use crate::broker::preferences::UserPreferences;
use crate::broker::shared_preview::SharedPreview;
use crate::broker::work_guard::WorkGuard;
use crate::protocol::AcquireRequest;
use crate::protocol::ApprovalPreviewDisposition;
use crate::protocol::ApprovalPreviewResult;
use crate::protocol::Backend;
use crate::protocol::FailureKind;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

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
    eyre::ensure!(
        super::interactive_desktop::is_current_interactive_default(),
        FailureKind::ApprovalUnavailable
    );
    let result = credential_shared_inner(request, pid, cancel, work, None)?;
    eyre::ensure!(
        result.task_dialog_hresult >= 0,
        FailureKind::ApprovalUnavailable
    );
    match result.disposition {
        ApprovalPreviewDisposition::ApprovedTest => Ok(true),
        ApprovalPreviewDisposition::DeniedTest | ApprovalPreviewDisposition::Closed => Ok(false),
        ApprovalPreviewDisposition::Cancelled => Err(FailureKind::RequestCancelled.into()),
        ApprovalPreviewDisposition::TimedOut => Err(FailureKind::ApprovalTimedOut.into()),
        ApprovalPreviewDisposition::Unavailable => Err(FailureKind::ApprovalUnavailable.into()),
    }
}

pub(crate) fn credential_shared(
    request: &AcquireRequest,
    pid: u32,
    cancel: &Arc<AtomicBool>,
    work: Option<WorkGuard>,
    shared: Arc<SharedPreview>,
) -> eyre::Result<ApprovalPreviewResult> {
    credential_shared_inner(request, pid, cancel, work, Some(shared))
}

fn credential_shared_inner(
    request: &AcquireRequest,
    pid: u32,
    cancel: &Arc<AtomicBool>,
    work: Option<WorkGuard>,
    shared: Option<Arc<SharedPreview>>,
) -> eyre::Result<ApprovalPreviewResult> {
    request.validate()?;
    let fixture = shared.as_ref().is_some_and(|item| item.synthetic_fixture());
    let allows_supply = shared.as_ref().is_some_and(|item| item.allows_supply());
    let cooldowns = UserPreferences::load_for_dialog().approval_cooldowns;
    let spec = build_credential_spec(request, pid, fixture, allows_supply, shared.is_some())
        .with_cooldowns(cooldowns);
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
        }
    } else {
        ApprovalDialogSpec {
            mode: ApprovalDialogMode::Credential,
            window_title: "teamy-broker item approval".into(),
            mode_notice: None,
            headline: format!("Allow {} to read this secret?", request.requesting_app),
            subtitle: "15-minute lease from approval. Does not renew on use.".into(),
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
}
