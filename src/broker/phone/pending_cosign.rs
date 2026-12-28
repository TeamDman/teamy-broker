use super::cosign_outcome::CosignOutcome;
use crate::broker::approval_deadline::ApprovalDeadline;
use crate::protocol::PhoneCosignManifestResult;
use crate::protocol::SharedPreviewSnapshot;
use crate::protocol::SignedUpdateManifest;
use std::fmt::Debug;
use std::fmt::Formatter;
use std::fmt::Result as FmtResult;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;
use std::time::Duration;
use std::time::Instant;
use tokio::sync::Notify;
use tokio::time;

/// Active bounded (60s) phone hardware co-sign request awaiting a verified ECDSA P-256 signature.
pub struct PendingCosign {
    snapshot: SharedPreviewSnapshot,
    generation: String,
    manifest: SignedUpdateManifest,
    deadline: Arc<ApprovalDeadline>,
    cancel: Arc<AtomicBool>,
    outcome: Mutex<Option<CosignOutcome>>,
    notify: Notify,
}

impl Debug for PendingCosign {
    fn fmt(&self, f: &mut Formatter<'_>) -> FmtResult {
        f.write_str("PendingCosign([update-cosign-v1])")
    }
}

impl PendingCosign {
    pub(super) fn new(
        generation: String,
        manifest: SignedUpdateManifest,
        cancel: Arc<AtomicBool>,
    ) -> eyre::Result<Self> {
        manifest.validate()?;
        let deadline = Arc::new(ApprovalDeadline::fixed(Duration::from_mins(1))?);
        let initial = deadline.snapshot();
        let snapshot = SharedPreviewSnapshot {
            kind: "update-cosign-v1".into(),
            request_id: uuid::Uuid::new_v4().to_string(),
            started_unix_ms: initial.started_unix_ms,
            expires_unix_ms: initial.expires_unix_ms,
            extension_count: 0,
            extension_added_secs: 0,
            credential: None,
            update_manifest: Some(Box::new(manifest.clone())),
            signing: None,
        };
        Ok(Self {
            snapshot,
            generation,
            manifest,
            deadline,
            cancel,
            outcome: Mutex::new(None),
            notify: Notify::new(),
        })
    }

    #[must_use]
    pub fn snapshot(&self) -> SharedPreviewSnapshot {
        self.snapshot.clone()
    }

    #[must_use]
    pub fn request_id(&self) -> &str {
        &self.snapshot.request_id
    }

    #[must_use]
    pub fn generation(&self) -> &str {
        &self.generation
    }

    #[must_use]
    pub fn manifest(&self) -> &SignedUpdateManifest {
        &self.manifest
    }

    fn terminal(&self) -> Option<CosignOutcome> {
        if self.cancel.load(Ordering::SeqCst) {
            Some(CosignOutcome::Cancelled)
        } else if self.deadline.is_expired() {
            Some(CosignOutcome::TimedOut)
        } else {
            None
        }
    }

    /// Inspect or finalize the terminal state of this co-sign request.
    ///
    /// # Panics
    /// Panics if internal synchronization mutexes are poisoned.
    #[must_use]
    pub fn outcome(&self) -> Option<CosignOutcome> {
        let mut guard = self.outcome.lock().expect("cosign outcome lock");
        if guard.is_none() {
            *guard = self.terminal();
            if guard.is_some() {
                self.deadline.close();
            }
        }
        guard.clone()
    }

    /// Resolve this request with an already-verified co-signature result.
    ///
    /// # Panics
    /// Panics if internal synchronization mutexes are poisoned.
    pub fn resolve_approved(&self, result: PhoneCosignManifestResult) -> bool {
        let mut guard = self.outcome.lock().expect("cosign outcome lock");
        if guard.is_none() {
            *guard = self.terminal();
        }
        if guard.is_some() {
            self.deadline.close();
            return false;
        }
        *guard = Some(CosignOutcome::Approved(result));
        self.deadline.close();
        drop(guard);
        self.notify.notify_waiters();
        true
    }

    /// Resolve this request with a terminal non-approval outcome (`Denied`, `Cancelled`, or `TimedOut`).
    ///
    /// # Panics
    /// Panics if internal synchronization mutexes are poisoned.
    pub fn resolve_terminal(&self, terminal: CosignOutcome) -> bool {
        if matches!(terminal, CosignOutcome::Approved(_)) {
            return false;
        }
        let mut guard = self.outcome.lock().expect("cosign outcome lock");
        if guard.is_none() {
            *guard = self.terminal();
        }
        if guard.is_some() {
            self.deadline.close();
            return false;
        }
        *guard = Some(terminal);
        self.deadline.close();
        drop(guard);
        self.notify.notify_waiters();
        true
    }

    /// Force-cancel this pending co-sign request (for example on phone revocation).
    ///
    /// # Panics
    /// Panics if internal synchronization mutexes are poisoned.
    pub fn invalidate(&self) {
        self.cancel.store(true, Ordering::SeqCst);
        let _ = self.resolve_terminal(CosignOutcome::Cancelled);
        self.deadline.close();
        self.notify.notify_waiters();
    }

    /// Await the terminal co-sign outcome, respecting monotonic/wall deadlines and caller cancellation.
    ///
    /// # Panics
    /// Panics if internal synchronization mutexes are poisoned.
    pub async fn wait(&self) -> CosignOutcome {
        loop {
            let notified = self.notify.notified();
            if let Some(outcome) = self.outcome() {
                return outcome;
            }
            let remaining = self
                .deadline
                .snapshot()
                .deadline
                .saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return self.outcome().unwrap_or(CosignOutcome::TimedOut);
            }
            let poll = remaining.min(Duration::from_millis(50));
            let _ = time::timeout(poll, notified).await;
        }
    }

    #[cfg(test)]
    pub(crate) fn expire_for_test(&self) {
        self.deadline.expire_monotonic_for_test();
        self.notify.notify_waiters();
    }
}
