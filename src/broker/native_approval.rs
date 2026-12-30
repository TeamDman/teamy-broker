use super::approval::Approval;
use super::preferences::UserPreferences;
use crate::platform::caller_process_tree::CallerProcessTree;
use crate::platform::fullscreen_guard;
use crate::platform::native_approval;
use crate::protocol::AcquireRequest;
use crate::protocol::ApprovalPreviewDisposition;
use crate::protocol::ApprovalPreviewResult;
use crate::protocol::FailureKind;
use crate::protocol::SignArtifactRequest;
use crate::protocol::SignTlsRequest;
use crate::protocol::wire;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;
use tokio::task;
use tokio::time;
#[derive(Debug)]
pub struct NativeApproval;
impl Approval for NativeApproval {
    fn fixture_decision<'a>(
        &'a self,
        request: &'a AcquireRequest,
        pid: u32,
        cancel: Arc<AtomicBool>,
        work: super::work_guard::WorkGuard,
        grant: Arc<super::credential_grant::CredentialGrant>,
    ) -> Pin<
        Box<
            dyn Future<Output = eyre::Result<super::approval_decision::ApprovalDecision>>
                + Send
                + 'a,
        >,
    > {
        self.fixture_decision_with_caller(
            request,
            pid,
            CallerProcessTree::capture(pid),
            cancel,
            work,
            grant,
        )
    }
    fn fixture_decision_with_caller<'a>(
        &'a self,
        request: &'a AcquireRequest,
        pid: u32,
        caller_tree: CallerProcessTree,
        cancel: Arc<AtomicBool>,
        work: super::work_guard::WorkGuard,
        grant: Arc<super::credential_grant::CredentialGrant>,
    ) -> Pin<
        Box<
            dyn Future<Output = eyre::Result<super::approval_decision::ApprovalDecision>>
                + Send
                + 'a,
        >,
    > {
        Box::pin(async move {
            eyre::ensure!(grant.synthetic_fixture, "fixture grant required");
            super::credential_approvals::approve_with_caller(
                request.clone(),
                pid,
                caller_tree,
                cancel,
                work,
                &grant,
            )
        })
    }
    fn decision<'a>(
        &'a self,
        request: &'a AcquireRequest,
        pid: u32,
        cancel: Arc<AtomicBool>,
        work: super::work_guard::WorkGuard,
    ) -> Pin<
        Box<
            dyn Future<Output = eyre::Result<super::approval_decision::ApprovalDecision>>
                + Send
                + 'a,
        >,
    > {
        self.decision_with_caller(request, pid, CallerProcessTree::capture(pid), cancel, work)
    }
    fn decision_with_caller<'a>(
        &'a self,
        request: &'a AcquireRequest,
        pid: u32,
        caller_tree: CallerProcessTree,
        cancel: Arc<AtomicBool>,
        work: super::work_guard::WorkGuard,
    ) -> Pin<
        Box<
            dyn Future<Output = eyre::Result<super::approval_decision::ApprovalDecision>>
                + Send
                + 'a,
        >,
    > {
        Box::pin(async move {
            if let Some(grant) =
                super::phone::Controller::resident()?.claim_or_auto_grant(request)?
            {
                super::credential_approvals::approve_with_caller(
                    request.clone(),
                    pid,
                    caller_tree,
                    cancel,
                    work,
                    &grant,
                )
            } else {
                let request = request.clone();
                let approved = task::spawn_blocking(move || {
                    native_approval::approve_tracked_with_duration_and_caller(
                        &request,
                        pid,
                        &caller_tree,
                        &cancel,
                        Some(work),
                    )
                })
                .await
                .map_err(|_redacted_error| eyre::Report::new(FailureKind::ApprovalUnavailable))??;
                Ok(match approved {
                    Some(duration) => {
                        super::approval_decision::ApprovalDecision::DesktopRead(duration)
                    }
                    None => super::approval_decision::ApprovalDecision::Denied,
                })
            }
        })
    }
    fn signing_decision<'a>(
        &'a self,
        request: &'a SignArtifactRequest,
        pid: u32,
        cancel: Arc<AtomicBool>,
        work: super::work_guard::WorkGuard,
    ) -> Pin<
        Box<
            dyn Future<Output = eyre::Result<super::approval_decision::ApprovalDecision>>
                + Send
                + 'a,
        >,
    > {
        self.signing_decision_with_caller(
            request,
            pid,
            CallerProcessTree::capture(pid),
            cancel,
            work,
        )
    }
    fn signing_decision_with_caller<'a>(
        &'a self,
        request: &'a SignArtifactRequest,
        pid: u32,
        caller_tree: CallerProcessTree,
        cancel: Arc<AtomicBool>,
        work: super::work_guard::WorkGuard,
    ) -> Pin<
        Box<
            dyn Future<Output = eyre::Result<super::approval_decision::ApprovalDecision>>
                + Send
                + 'a,
        >,
    > {
        self.signing_decision_with_context(request, pid, caller_tree, false, cancel, work)
    }
    fn signing_decision_with_context<'a>(
        &'a self,
        request: &'a SignArtifactRequest,
        pid: u32,
        caller_tree: CallerProcessTree,
        pfx_cached: bool,
        cancel: Arc<AtomicBool>,
        work: super::work_guard::WorkGuard,
    ) -> Pin<
        Box<
            dyn Future<Output = eyre::Result<super::approval_decision::ApprovalDecision>>
                + Send
                + 'a,
        >,
    > {
        let request = request.clone();
        Box::pin(async move {
            let controller = super::phone::Controller::resident()?;
            if controller.can_auto_route()? {
                return super::signing_approvals::approve_signing_with_phone(
                    &controller,
                    &request,
                    pid,
                    caller_tree,
                    pfx_cached,
                    cancel,
                    work,
                )
                .await;
            }
            let approved = task::spawn_blocking(move || {
                native_approval::approve_signing_tracked_with_duration_and_caller(
                    &request,
                    pid,
                    &caller_tree,
                    &cancel,
                    Some(work),
                )
            })
            .await
            .map_err(|_redacted_error| eyre::Report::new(FailureKind::ApprovalUnavailable))??;
            Ok(match approved {
                Some(duration) => super::approval_decision::ApprovalDecision::DesktopRead(duration),
                None => super::approval_decision::ApprovalDecision::Denied,
            })
        })
    }
    fn tls_signing_decision_with_context<'a>(
        &'a self,
        request: &'a SignTlsRequest,
        pid: u32,
        caller_tree: CallerProcessTree,
        pfx_cached: bool,
        cancel: Arc<AtomicBool>,
        work: super::work_guard::WorkGuard,
    ) -> Pin<
        Box<
            dyn Future<Output = eyre::Result<super::approval_decision::ApprovalDecision>>
                + Send
                + 'a,
        >,
    > {
        let request = request.clone();
        Box::pin(async move {
            let controller = super::phone::Controller::resident()?;
            if controller.can_auto_route()? {
                return super::signing_approvals::approve_tls_signing_with_phone(
                    &controller,
                    &request,
                    pid,
                    caller_tree,
                    pfx_cached,
                    cancel,
                    work,
                )
                .await;
            }
            let approved = task::spawn_blocking(move || {
                native_approval::approve_tls_signing_tracked_with_caller(
                    &request,
                    pid,
                    &caller_tree,
                    &cancel,
                    Some(work),
                )
            })
            .await
            .map_err(|_redacted_error| eyre::Report::new(FailureKind::ApprovalUnavailable))??;
            Ok(if approved {
                super::approval_decision::ApprovalDecision::DesktopRead(
                    super::grants::ApprovalDuration::Once15m,
                )
            } else {
                super::approval_decision::ApprovalDecision::Denied
            })
        })
    }
    fn preview<'a>(
        &'a self,
        pid: u32,
        cancel: Arc<AtomicBool>,
        work: super::work_guard::WorkGuard,
    ) -> Pin<Box<dyn Future<Output = eyre::Result<ApprovalPreviewResult>> + Send + 'a>> {
        self.preview_with_caller(pid, CallerProcessTree::capture(pid), cancel, work)
    }
    fn preview_with_caller<'a>(
        &'a self,
        pid: u32,
        caller_tree: CallerProcessTree,
        cancel: Arc<AtomicBool>,
        work: super::work_guard::WorkGuard,
    ) -> Pin<Box<dyn Future<Output = eyre::Result<ApprovalPreviewResult>> + Send + 'a>> {
        Box::pin(async move {
            let _pending_work = work.phase(super::work_kind::WorkKind::Approval);
            let preferences = UserPreferences::load_for_dialog();
            let fullscreen_state = fullscreen_guard::detect_fullscreen_game();
            if preferences.suppress_desktop_dialog_in_fullscreen && fullscreen_state.is_fullscreen()
            {
                let phone_available =
                    super::phone::Controller::resident().is_ok_and(|c| c.is_connected());
                tracing::info!(
                    fullscreen_state = ?fullscreen_state,
                    phone_available,
                    "Suppressed desktop approval dialog during fullscreen application"
                );
                if !phone_available {
                    return Err(FailureKind::ApprovalUnavailable.into());
                }
                let started_unix_ms = wire::unix_ms()?;
                let shared = super::shared_preview::SharedPreviewHub::resident()
                    .begin(Arc::clone(&cancel))?;
                while shared.outcome().is_none() {
                    time::sleep(Duration::from_millis(20)).await;
                }
                let disposition = shared.outcome().expect("resolved preview");
                return native_approval::suppressed_preview_result(
                    pid,
                    started_unix_ms,
                    disposition,
                );
            }
            let shared =
                super::shared_preview::SharedPreviewHub::resident().begin(Arc::clone(&cancel))?;
            let request = Arc::clone(&shared);
            let mut result = task::spawn_blocking(move || {
                native_approval::preview_shared_with_caller(
                    pid,
                    &caller_tree,
                    &cancel,
                    work,
                    request,
                )
            })
            .await
            .map_err(|_redacted_error| eyre::Report::new(FailureKind::ApprovalUnavailable))??;
            if result.disposition == ApprovalPreviewDisposition::Unavailable {
                shared.resolve(result.disposition);
            }
            while shared.outcome().is_none() {
                time::sleep(Duration::from_millis(20)).await;
            }
            result.disposition = shared.outcome().expect("resolved preview");
            result.finished_unix_ms = wire::unix_ms()?;
            Ok(result)
        })
    }
    fn approve<'a>(
        &'a self,
        request: &'a AcquireRequest,
        pid: u32,
        cancel: Arc<AtomicBool>,
        work: super::work_guard::WorkGuard,
    ) -> Pin<Box<dyn Future<Output = eyre::Result<bool>> + Send + 'a>> {
        let request = request.clone();
        Box::pin(async move {
            task::spawn_blocking(move || {
                native_approval::approve_tracked(&request, pid, &cancel, Some(work))
            })
            .await
            .map_err(|_redacted_error| eyre::Report::new(FailureKind::ApprovalUnavailable))?
        })
    }
}
