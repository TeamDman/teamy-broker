use super::approval_decision::ApprovalDecision as A;
use super::grants::ApprovalDuration;
use super::preferences::UserPreferences;
use super::shared_preview::SharedPreview;
use super::shared_preview::SharedPreviewHub;
use crate::platform::caller_process_tree::CallerProcessTree;
use crate::platform::fullscreen_guard;
use crate::platform::fullscreen_guard::FullscreenGameState;
use crate::platform::native_approval;
use crate::protocol::AcquireRequest;
use crate::protocol::ApprovalPreviewDisposition as D;
use crate::protocol::FailureKind as F;
use std::pin;
use std::sync::Arc;
use std::sync::OnceLock;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;
use std::time::Duration;
use tokio::task;
use tokio::time;
pub fn hub() -> &'static SharedPreviewHub {
    static HUB: OnceLock<SharedPreviewHub> = OnceLock::new();
    HUB.get_or_init(SharedPreviewHub::default)
}
/// # Errors
/// Rejects invalid metadata, unavailable state, cancellation or expiry.
pub fn approve(
    request: AcquireRequest,
    pid: u32,
    cancel: Arc<AtomicBool>,
    work: super::work_guard::WorkGuard,
    grant: &Arc<super::credential_grant::CredentialGrant>,
) -> eyre::Result<super::approval_decision::ApprovalDecision> {
    approve_with_caller(
        request,
        pid,
        CallerProcessTree::capture(pid),
        cancel,
        work,
        grant,
    )
}

/// # Errors
/// Rejects invalid metadata, unavailable state, cancellation or expiry.
pub fn approve_with_caller(
    request: AcquireRequest,
    pid: u32,
    caller_tree: CallerProcessTree,
    cancel: Arc<AtomicBool>,
    work: super::work_guard::WorkGuard,
    grant: &Arc<super::credential_grant::CredentialGrant>,
) -> eyre::Result<super::approval_decision::ApprovalDecision> {
    approve_with_fullscreen_state(
        request,
        pid,
        caller_tree,
        cancel,
        work,
        grant,
        grant.effective_preferences(),
        fullscreen_guard::detect_fullscreen_game(),
    )
}

#[expect(
    clippy::too_many_arguments,
    reason = "Explicitly injects caller ancestry, preferences, and fullscreen state for deterministic testing"
)]
pub(crate) fn approve_with_fullscreen_state(
    request: AcquireRequest,
    pid: u32,
    caller_tree: CallerProcessTree,
    cancel: Arc<AtomicBool>,
    work: super::work_guard::WorkGuard,
    grant: &Arc<super::credential_grant::CredentialGrant>,
    preferences: UserPreferences,
    fullscreen_state: FullscreenGameState,
) -> eyre::Result<super::approval_decision::ApprovalDecision> {
    if preferences.suppress_desktop_dialog_in_fullscreen && fullscreen_state.is_fullscreen() {
        let phone_available = grant.phone_connected();
        tracing::info!(
            fullscreen_state = ?fullscreen_state,
            phone_available,
            "Suppressed desktop approval dialog during fullscreen application"
        );
        if !phone_available {
            return Err(F::ApprovalUnavailable.into());
        }
        let shared = grant.begin(request, pid, cancel)?;
        let watched = Arc::clone(&shared);
        tokio::spawn(async move {
            let _work = work;
            while watched.outcome().is_none() {
                time::sleep(Duration::from_millis(20)).await;
            }
        });
        return Ok(super::approval_decision::ApprovalDecision::Shared(shared));
    }

    let shared = grant.begin(request.clone(), pid, Arc::clone(&cancel))?;
    let native = Arc::clone(&shared);
    task::spawn_blocking(move || {
        match native_approval::credential_shared_with_caller(
            &request,
            pid,
            &caller_tree,
            &cancel,
            Some(work),
            Arc::clone(&native),
        ) {
            Ok(result) if result.task_dialog_hresult >= 0 => {}
            _ => {
                native.resolve(D::Unavailable);
            }
        }
    });
    Ok(super::approval_decision::ApprovalDecision::Shared(shared))
}
/// # Errors
/// Rejects invalid metadata, unavailable state, cancellation or expiry.
pub async fn resolve(
    shared: Arc<SharedPreview>,
    provider: impl Future<Output = eyre::Result<zeroize::Zeroizing<Vec<u8>>>>,
) -> eyre::Result<zeroize::Zeroizing<Vec<u8>>> {
    let _guard = super::credential_resolution_guard::CredentialResolutionGuard(Arc::clone(&shared));
    let mut provider = pin::pin!(provider);
    let mut completed = false;
    loop {
        if shared.outcome().is_some() {
            return match decision(&shared)? {
                super::approval_decision::ApprovalDecision::Supplied { bytes, .. } => Ok(bytes),
                super::approval_decision::ApprovalDecision::Denied => Err(F::UserDenied.into()),
                _ => Err(F::ApprovalUnavailable.into()),
            };
        }
        tokio::select! {
            result=&mut provider,if !completed&&shared.provider_requested.load(Ordering::Acquire)=>{
                completed=true;
                match result{Ok(bytes) if !bytes.is_empty()=>{shared.provider_value(bytes);},_=>{shared.provider_failed.store(true,Ordering::Release);}}
            },
            ()=time::sleep(Duration::from_millis(20))=>{},
        }
    }
}

/// # Errors
/// Rejects invalid metadata, unavailable state, cancellation or expiry.
pub fn decision(
    shared: &SharedPreview,
) -> eyre::Result<super::approval_decision::ApprovalDecision> {
    match shared.outcome() {
        Some(D::ApprovedTest) => Ok(shared.take_supply().map_or_else(
            || A::DesktopRead(shared.selected_duration()),
            |bytes| A::Supplied {
                bytes,
                duration: ApprovalDuration::Once15m,
            },
        )),
        Some(D::DeniedTest | D::Closed) => Ok(A::Denied),
        Some(D::Cancelled) => Err(F::RequestCancelled.into()),
        Some(D::TimedOut) => Err(F::ApprovalTimedOut.into()),
        _ => Err(F::ApprovalUnavailable.into()),
    }
}
