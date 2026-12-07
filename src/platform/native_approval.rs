use super::approval_dialog_model::ApprovalDialogMode;
use super::approval_dialog_model::ApprovalDialogSpec;
use super::approval_dialog_model::ApprovalMetadataRow;
use super::approval_dialog_model::ApprovalStatusBanner;
use super::approval_dialog_model::BannerTone;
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
    let spec = build_credential_spec(request, pid, fixture, allows_supply, shared.is_some());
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
        Backend::Memory => "Broker memory (zeroizing · 15-min hard lease)".to_owned(),
        Backend::WindowsCredentialManager(target) => {
            format!("Windows Credential Manager: {target}")
        }
        Backend::WellKnownFile(path) => format!("DPAPI file: {path}"),
    };
    let rows = vec![
        ApprovalMetadataRow {
            label: "REQUESTING APP".into(),
            value: format!("{}  (PID {pid})", request.requesting_app),
            monospace: false,
            emphasize: true,
        },
        ApprovalMetadataRow {
            label: "SECRET REF".into(),
            value: request.secret_ref.clone(),
            monospace: true,
            emphasize: true,
        },
        ApprovalMetadataRow {
            label: "ACCOUNT".into(),
            value: request.account.clone(),
            monospace: true,
            emphasize: false,
        },
        ApprovalMetadataRow {
            label: "DESTINATION".into(),
            value: request.destination.clone(),
            monospace: true,
            emphasize: false,
        },
        ApprovalMetadataRow {
            label: "PURPOSE".into(),
            value: request.purpose.clone(),
            monospace: false,
            emphasize: false,
        },
        ApprovalMetadataRow {
            label: "STORAGE".into(),
            value: storage,
            monospace: false,
            emphasize: false,
        },
    ];

    if fixture {
        ApprovalDialogSpec {
            mode: ApprovalDialogMode::SyntheticFixture,
            window_title: "teamy-broker item approval (ISOLATED FIXTURE)".into(),
            badge: "ISOLATED SYNTHETIC FIXTURE".into(),
            headline: "Synthetic credential fixture test".into(),
            subtitle: "No live provider, op process, or vault read is possible. Memory lease only."
                .into(),
            rows,
            initial_banner: Some(ApprovalStatusBanner {
                tone: BannerTone::Warning,
                text: "ISOLATED TEST: enter only teamy-fixture-input-v1, or choose Use fixture provider for a built-in constant."
                    .into(),
            }),
            approve_label: "Use fixture provider".into(),
            deny_label: "Deny".into(),
            supply_label: "Send entered credential".into(),
            supply_hint: "Enter only teamy-fixture-input-v1; other values are rejected.".into(),
            footer_note:
                "X / Esc closes only this desktop window; Deny cancels both devices. Timing out denies."
                    .into(),
            show_supply_section: allows_supply,
        }
    } else {
        ApprovalDialogSpec {
            mode: ApprovalDialogMode::Credential,
            window_title: "teamy-broker item approval".into(),
            badge: "CREDENTIAL REQUEST".into(),
            headline: "Approve exact credential access".into(),
            subtitle:
                "Fixed 15-minute hard lease from approval. Activity never renews it. Purge cannot revoke caller copies or upstream tokens."
                    .into(),
            rows,
            initial_banner: shared_mode.then(|| ApprovalStatusBanner {
                tone: BannerTone::Info,
                text: "Choose desktop 1Password, masked manual supply, or Deny.".into(),
            }),
            approve_label: "Use desktop 1Password".into(),
            deny_label: "Deny".into(),
            supply_label: "Send entered credential".into(),
            supply_hint: "Masked manual entry (window is capture-excluded while active).".into(),
            footer_note: if shared_mode {
                "Cooperative same-user boundary. X / Esc dismisses only this desktop window; Deny resolves both devices. Timing out denies."
                    .into()
            } else {
                "Cooperative same-user boundary. Deny is selected by default; closing, Esc, or timing out denies."
                    .into()
            },
            show_supply_section: allows_supply,
        }
    }
}

pub(crate) fn build_preview_spec(pid: u32) -> ApprovalDialogSpec {
    ApprovalDialogSpec {
        mode: ApprovalDialogMode::PreviewDummy,
        window_title: "TEST/DUMMY - teamy-broker resident approval preview".into(),
        badge: "TEST / DUMMY · NO VAULT".into(),
        headline: "Can you see this resident broker window?".into(),
        subtitle:
            "Harmless UI visibility check using the resident broker's custom native approval window."
                .into(),
        rows: vec![
            ApprovalMetadataRow {
                label: "VAULT ACCESS".into(),
                value: "NONE — no 1Password invocation, storage write, or lease creation is possible"
                    .into(),
                monospace: false,
                emphasize: true,
            },
            ApprovalMetadataRow {
                label: "TEST CLIENT".into(),
                value: format!("Connected process ID {pid}"),
                monospace: true,
                emphasize: false,
            },
            ApprovalMetadataRow {
                label: "HOW TO VERIFY".into(),
                value: "Choose Deny test to confirm you saw this exact window (Approve test is also harmless)."
                    .into(),
                monospace: false,
                emphasize: false,
            },
        ],
        initial_banner: Some(ApprovalStatusBanner {
            tone: BannerTone::Info,
            text: "Expires automatically after 60 seconds or cancellation. Approve/Deny resolves every device; X/Esc dismisses desktop only."
                .into(),
        }),
        approve_label: "Approve test (no secret)".into(),
        deny_label: "Deny test".into(),
        supply_label: "Send entered credential".into(),
        supply_hint: String::new(),
        footer_note: "Fixed dummy preview content. Deny test is selected by default.".into(),
        show_supply_section: false,
    }
}

/// Fixed harmless presentation; neither this function nor its caller acquires a credential.
pub(crate) fn preview_shared(
    pid: u32,
    cancel: &Arc<AtomicBool>,
    work: WorkGuard,
    shared: Arc<SharedPreview>,
) -> eyre::Result<ApprovalPreviewResult> {
    let spec = build_preview_spec(pid);
    super::approval_dialog::show_shared(&spec, pid, cancel, Some(work), true, Some(shared))
}
