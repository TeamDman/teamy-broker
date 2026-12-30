use crate::platform::caller_process_tree::CallerProcessTree;
use crate::protocol::AcquireRequest;
use crate::protocol::ApprovalPreviewResult;
use crate::protocol::FailureKind;
use crate::protocol::SignArtifactRequest;
use crate::protocol::SignTlsRequest;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
pub trait Approval: Send + Sync {
    fn preview<'a>(
        &'a self,
        _pid: u32,
        _cancel: Arc<AtomicBool>,
        _work: super::work_guard::WorkGuard,
    ) -> Pin<Box<dyn Future<Output = eyre::Result<ApprovalPreviewResult>> + Send + 'a>> {
        Box::pin(async { Err(FailureKind::ApprovalUnavailable.into()) })
    }
    fn preview_with_caller<'a>(
        &'a self,
        pid: u32,
        _caller_tree: CallerProcessTree,
        cancel: Arc<AtomicBool>,
        work: super::work_guard::WorkGuard,
    ) -> Pin<Box<dyn Future<Output = eyre::Result<ApprovalPreviewResult>> + Send + 'a>> {
        self.preview(pid, cancel, work)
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
        Box::pin(async move {
            Ok(if self.approve(request, pid, cancel, work).await? {
                super::approval_decision::ApprovalDecision::DesktopRead(
                    super::grants::ApprovalDuration::Once15m,
                )
            } else {
                super::approval_decision::ApprovalDecision::Denied
            })
        })
    }
    fn decision_with_caller<'a>(
        &'a self,
        request: &'a AcquireRequest,
        pid: u32,
        _caller_tree: CallerProcessTree,
        cancel: Arc<AtomicBool>,
        work: super::work_guard::WorkGuard,
    ) -> Pin<
        Box<
            dyn Future<Output = eyre::Result<super::approval_decision::ApprovalDecision>>
                + Send
                + 'a,
        >,
    > {
        self.decision(request, pid, cancel, work)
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
        Box::pin(async move {
            let scope = request.signing_scope_request();
            self.decision(&scope, pid, cancel, work).await
        })
    }
    fn signing_decision_with_caller<'a>(
        &'a self,
        request: &'a SignArtifactRequest,
        pid: u32,
        _caller_tree: CallerProcessTree,
        cancel: Arc<AtomicBool>,
        work: super::work_guard::WorkGuard,
    ) -> Pin<
        Box<
            dyn Future<Output = eyre::Result<super::approval_decision::ApprovalDecision>>
                + Send
                + 'a,
        >,
    > {
        self.signing_decision(request, pid, cancel, work)
    }
    fn signing_decision_with_context<'a>(
        &'a self,
        request: &'a SignArtifactRequest,
        pid: u32,
        caller_tree: CallerProcessTree,
        _pfx_cached: bool,
        cancel: Arc<AtomicBool>,
        work: super::work_guard::WorkGuard,
    ) -> Pin<
        Box<
            dyn Future<Output = eyre::Result<super::approval_decision::ApprovalDecision>>
                + Send
                + 'a,
        >,
    > {
        self.signing_decision_with_caller(request, pid, caller_tree, cancel, work)
    }
    fn tls_signing_decision_with_context<'a>(
        &'a self,
        request: &'a SignTlsRequest,
        pid: u32,
        caller_tree: CallerProcessTree,
        _pfx_cached: bool,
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
            let scope = request.signing_scope_request();
            self.decision_with_caller(&scope, pid, caller_tree, cancel, work)
                .await
        })
    }
    fn fixture_decision<'a>(
        &'a self,
        _request: &'a AcquireRequest,
        _pid: u32,
        _cancel: Arc<AtomicBool>,
        _work: super::work_guard::WorkGuard,
        _grant: Arc<super::credential_grant::CredentialGrant>,
    ) -> Pin<
        Box<
            dyn Future<Output = eyre::Result<super::approval_decision::ApprovalDecision>>
                + Send
                + 'a,
        >,
    > {
        Box::pin(async { Err(FailureKind::ApprovalUnavailable.into()) })
    }
    fn fixture_decision_with_caller<'a>(
        &'a self,
        request: &'a AcquireRequest,
        pid: u32,
        _caller_tree: CallerProcessTree,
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
        self.fixture_decision(request, pid, cancel, work, grant)
    }
    fn approve<'a>(
        &'a self,
        request: &'a AcquireRequest,
        pid: u32,
        cancel: Arc<AtomicBool>,
        work: super::work_guard::WorkGuard,
    ) -> Pin<Box<dyn Future<Output = eyre::Result<bool>> + Send + 'a>>;
}
