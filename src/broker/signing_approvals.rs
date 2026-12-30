use super::approval_decision::ApprovalDecision;
use super::grants::ApprovalDuration;
use super::op_display_names::OpDisplayNames;
use super::phone::Controller;
use super::phone::PendingSigning;
use super::phone::SigningApprovalOutcome;
use super::preferences::UserPreferences;
use super::signing_profile::SigningProfile;
use super::work_guard::WorkGuard;
use crate::platform::caller_process_tree::CallerProcessTree;
use crate::platform::fullscreen_guard;
use crate::platform::fullscreen_guard::FullscreenGameState;
use crate::platform::interactive_desktop;
use crate::platform::native_approval;
use crate::protocol::ApprovalPreviewDisposition;
use crate::protocol::FailureKind;
use crate::protocol::SignArtifactRequest;
use crate::protocol::SignTlsRequest;
use crate::protocol::SigningContext;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;
use std::time::Duration;
use tokio::task;
use tokio::task::JoinHandle;
use tokio::time;

/// Race desktop signing approval against an online paired phone (`sign-artifact-v1`).
///
/// The phone can approve desktop 1Password read OR directly supply the signing passphrase
/// (and optional encrypted PFX base64 when not yet cached on desktop), avoiding desktop
/// Windows Hello when away from the desk. Closing the desktop window alone (`Esc`/`X`)
/// leaves the phone request live; explicit `Deny`, cancellation, or timeout fails closed.
///
/// # Errors
/// Returns typed `FailureKind` errors on denial, cancellation, timeout, or unavailable state.
pub async fn approve_signing_with_phone(
    controller: &Arc<Controller>,
    request: &SignArtifactRequest,
    pid: u32,
    caller_tree: CallerProcessTree,
    pfx_cached: bool,
    cancel: Arc<AtomicBool>,
    work: WorkGuard,
) -> eyre::Result<ApprovalDecision> {
    approve_signing_with_state(
        controller,
        request,
        pid,
        caller_tree,
        pfx_cached,
        cancel,
        work,
        controller.effective_preferences(),
        fullscreen_guard::detect_fullscreen_game(),
        true,
    )
    .await
}

#[expect(
    clippy::too_many_arguments,
    reason = "Explicitly injects controller, preferences, fullscreen state, and dialog spawning for deterministic offline tests"
)]
pub(crate) async fn approve_signing_with_state(
    controller: &Arc<Controller>,
    request: &SignArtifactRequest,
    pid: u32,
    caller_tree: CallerProcessTree,
    pfx_cached: bool,
    cancel: Arc<AtomicBool>,
    work: WorkGuard,
    preferences: UserPreferences,
    fullscreen_state: FullscreenGameState,
    allow_desktop_dialog: bool,
) -> eyre::Result<ApprovalDecision> {
    let profile = SigningProfile::load_for_dialog();
    let display_names = OpDisplayNames::load_for_dialog();
    let display_label = native_approval::resolve_friendly_reference(
        &request.pfx_secret_ref,
        profile.as_ref(),
        &display_names,
    );
    let caller_chain = caller_tree.format_chain();
    let max_grant = preferences.max_grant_duration_for_tier(request.tier);
    let context = SigningContext::from_request(
        request,
        pid,
        pfx_cached,
        display_label,
        caller_chain,
        Some(max_grant),
    )?;

    let suppress_desktop = !allow_desktop_dialog
        || (preferences.suppress_desktop_dialog_in_fullscreen && fullscreen_state.is_fullscreen())
        || !interactive_desktop::is_current_interactive_default();

    if suppress_desktop && !controller.is_connected() {
        return Err(FailureKind::ApprovalUnavailable.into());
    }

    let pending = controller.begin_signing(context, Arc::clone(&cancel))?;
    let _hold_work = work;

    let desktop_cancel = Arc::new(AtomicBool::new(false));
    let watcher_handle = (!suppress_desktop).then(|| {
        spawn_desktop_signing_race(
            controller,
            request,
            pid,
            caller_tree,
            preferences,
            &pending,
            &cancel,
            &desktop_cancel,
        )
    });

    let outcome = pending.wait().await;
    desktop_cancel.store(true, Ordering::SeqCst);
    if let Some(handle) = watcher_handle {
        handle.abort();
    }

    match outcome {
        SigningApprovalOutcome::DesktopRead(duration) => {
            Ok(ApprovalDecision::DesktopRead(duration))
        }
        SigningApprovalOutcome::Supplied {
            passphrase,
            pfx_base64,
            duration,
        } => Ok(ApprovalDecision::SuppliedSigning {
            passphrase,
            pfx_base64,
            duration,
        }),
        SigningApprovalOutcome::Denied => Ok(ApprovalDecision::Denied),
        SigningApprovalOutcome::TimedOut => Err(FailureKind::ApprovalTimedOut.into()),
        SigningApprovalOutcome::Cancelled => Err(FailureKind::RequestCancelled.into()),
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "Coordinates the racing native signing dialog and watcher explicitly without a parameter bag"
)]
fn spawn_desktop_signing_race(
    controller: &Arc<Controller>,
    request: &SignArtifactRequest,
    pid: u32,
    caller_tree: CallerProcessTree,
    preferences: UserPreferences,
    pending: &Arc<PendingSigning>,
    cancel: &Arc<AtomicBool>,
    desktop_cancel: &Arc<AtomicBool>,
) -> JoinHandle<()> {
    let pending_for_dialog = Arc::clone(pending);
    let cancel_for_dialog = Arc::clone(desktop_cancel);
    let request_for_dialog = request.clone();
    let controller_for_dialog = Arc::clone(controller);
    let authoritative_deadline = pending.deadline();
    task::spawn_blocking(move || {
        match native_approval::show_signing_dialog_with_caller(
            &request_for_dialog,
            pid,
            &caller_tree,
            &cancel_for_dialog,
            None,
            preferences,
            true,
            Some(authoritative_deadline),
        ) {
            Ok(outcome) if outcome.preview.task_dialog_hresult >= 0 => {
                match outcome.preview.disposition {
                    ApprovalPreviewDisposition::ApprovedTest => {
                        let duration = outcome
                            .duration
                            .validate_for_tier(
                                request_for_dialog.tier,
                                preferences.max_grant_duration_for_tier(request_for_dialog.tier),
                            )
                            .unwrap_or(ApprovalDuration::Once15m);
                        let _ = pending_for_dialog.resolve_desktop_read(duration);
                    }
                    ApprovalPreviewDisposition::DeniedTest => {
                        let _ = pending_for_dialog.resolve_denied();
                    }
                    ApprovalPreviewDisposition::Closed
                    | ApprovalPreviewDisposition::Cancelled
                    | ApprovalPreviewDisposition::TimedOut
                    | ApprovalPreviewDisposition::Unavailable => {
                        // Esc/X or local desktop timeout closes only desktop while phone remains live.
                    }
                }
            }
            _ => {
                if controller_for_dialog.is_connected() {
                    tracing::warn!(
                        "Desktop signing dialog unavailable while paired phone is connected; keeping phone request live"
                    );
                } else {
                    let _ = pending_for_dialog.resolve_cancelled();
                }
            }
        }
    });

    let pending_watch = Arc::clone(pending);
    let cancel_watch = Arc::clone(cancel);
    let desktop_cancel_watch = Arc::clone(desktop_cancel);
    tokio::spawn(async move {
        while !pending_watch.is_resolved() && !cancel_watch.load(Ordering::SeqCst) {
            time::sleep(Duration::from_millis(20)).await;
        }
        desktop_cancel_watch.store(true, Ordering::SeqCst);
    })
}

/// Race desktop local TLS certificate approval against an online paired phone (`sign-artifact-v1`
/// with `local-tls-signing` tier, strictly single-use).
///
/// # Errors
/// Returns typed `FailureKind` errors on denial, cancellation, timeout, or unavailable state.
pub async fn approve_tls_signing_with_phone(
    controller: &Arc<Controller>,
    request: &SignTlsRequest,
    pid: u32,
    caller_tree: CallerProcessTree,
    pfx_cached: bool,
    cancel: Arc<AtomicBool>,
    work: WorkGuard,
) -> eyre::Result<ApprovalDecision> {
    approve_tls_signing_with_state(
        controller,
        request,
        pid,
        caller_tree,
        pfx_cached,
        cancel,
        work,
        controller.effective_preferences(),
        fullscreen_guard::detect_fullscreen_game(),
        true,
    )
    .await
}

#[expect(
    clippy::too_many_arguments,
    reason = "Explicitly injects controller, preferences, fullscreen state, and dialog spawning for deterministic offline tests"
)]
pub(crate) async fn approve_tls_signing_with_state(
    controller: &Arc<Controller>,
    request: &SignTlsRequest,
    pid: u32,
    caller_tree: CallerProcessTree,
    pfx_cached: bool,
    cancel: Arc<AtomicBool>,
    work: WorkGuard,
    preferences: UserPreferences,
    fullscreen_state: FullscreenGameState,
    allow_desktop_dialog: bool,
) -> eyre::Result<ApprovalDecision> {
    let profile = SigningProfile::load_for_dialog();
    let display_names = OpDisplayNames::load_for_dialog();
    let display_label = native_approval::resolve_friendly_reference(
        &request.ca_pfx_secret_ref,
        profile.as_ref(),
        &display_names,
    );
    let caller_chain = caller_tree.format_chain();
    let context =
        SigningContext::from_tls_request(request, pid, pfx_cached, display_label, caller_chain)?;

    let suppress_desktop = !allow_desktop_dialog
        || (preferences.suppress_desktop_dialog_in_fullscreen && fullscreen_state.is_fullscreen())
        || !interactive_desktop::is_current_interactive_default();

    if suppress_desktop && !controller.is_connected() {
        return Err(FailureKind::ApprovalUnavailable.into());
    }

    let pending = controller.begin_signing(context, Arc::clone(&cancel))?;
    let _hold_work = work;

    let desktop_cancel = Arc::new(AtomicBool::new(false));
    let watcher_handle = (!suppress_desktop).then(|| {
        spawn_desktop_tls_signing_race(
            controller,
            request,
            pid,
            caller_tree,
            preferences,
            &pending,
            &cancel,
            &desktop_cancel,
        )
    });

    let outcome = pending.wait().await;
    desktop_cancel.store(true, Ordering::SeqCst);
    if let Some(handle) = watcher_handle {
        handle.abort();
    }

    match outcome {
        SigningApprovalOutcome::DesktopRead(duration) => {
            Ok(ApprovalDecision::DesktopRead(duration))
        }
        SigningApprovalOutcome::Supplied {
            passphrase,
            pfx_base64,
            duration,
        } => Ok(ApprovalDecision::SuppliedSigning {
            passphrase,
            pfx_base64,
            duration,
        }),
        SigningApprovalOutcome::Denied => Ok(ApprovalDecision::Denied),
        SigningApprovalOutcome::TimedOut => Err(FailureKind::ApprovalTimedOut.into()),
        SigningApprovalOutcome::Cancelled => Err(FailureKind::RequestCancelled.into()),
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "Coordinates the racing native TLS signing dialog and watcher explicitly without a parameter bag"
)]
fn spawn_desktop_tls_signing_race(
    controller: &Arc<Controller>,
    request: &SignTlsRequest,
    pid: u32,
    caller_tree: CallerProcessTree,
    preferences: UserPreferences,
    pending: &Arc<PendingSigning>,
    cancel: &Arc<AtomicBool>,
    desktop_cancel: &Arc<AtomicBool>,
) -> JoinHandle<()> {
    let pending_for_dialog = Arc::clone(pending);
    let cancel_for_dialog = Arc::clone(desktop_cancel);
    let request_for_dialog = request.clone();
    let controller_for_dialog = Arc::clone(controller);
    let authoritative_deadline = pending.deadline();
    task::spawn_blocking(move || {
        match native_approval::show_tls_signing_dialog_with_caller(
            &request_for_dialog,
            pid,
            &caller_tree,
            &cancel_for_dialog,
            None,
            preferences,
            true,
            Some(authoritative_deadline),
        ) {
            Ok(outcome) if outcome.preview.task_dialog_hresult >= 0 => {
                match outcome.preview.disposition {
                    ApprovalPreviewDisposition::ApprovedTest => {
                        let _ = pending_for_dialog.resolve_desktop_read(ApprovalDuration::Once15m);
                    }
                    ApprovalPreviewDisposition::DeniedTest => {
                        let _ = pending_for_dialog.resolve_denied();
                    }
                    ApprovalPreviewDisposition::Closed
                    | ApprovalPreviewDisposition::Cancelled
                    | ApprovalPreviewDisposition::TimedOut
                    | ApprovalPreviewDisposition::Unavailable => {}
                }
            }
            _ => {
                if controller_for_dialog.is_connected() {
                    tracing::warn!(
                        "Desktop TLS signing dialog unavailable while paired phone is connected; keeping phone request live"
                    );
                } else {
                    let _ = pending_for_dialog.resolve_cancelled();
                }
            }
        }
    });

    let pending_watch = Arc::clone(pending);
    let cancel_watch = Arc::clone(cancel);
    let desktop_cancel_watch = Arc::clone(desktop_cancel);
    tokio::spawn(async move {
        while !pending_watch.is_resolved() && !cancel_watch.load(Ordering::SeqCst) {
            time::sleep(Duration::from_millis(20)).await;
        }
        desktop_cancel_watch.store(true, Ordering::SeqCst);
    })
}
