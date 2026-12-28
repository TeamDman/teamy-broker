use super::signing_approval_outcome::SigningApprovalOutcome;
use crate::broker::approval_deadline::ApprovalDeadline;
use crate::broker::grants::ApprovalDuration;
use crate::protocol::MAX_SECRET;
use crate::protocol::MAX_SIGNING_PFX_BASE64;
use crate::protocol::SensitivityTier;
use crate::protocol::SharedPreviewSnapshot;
use crate::protocol::SigningContext;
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
use zeroize::Zeroizing;

/// Active bounded `sign-artifact-v1` request racing desktop approval against the paired phone.
///
/// First valid decision wins atomically; closing the desktop window alone does not cancel the
/// phone request, while explicit denial, caller cancellation, deadline expiry, or phone revocation
/// fail closed across both devices and wipe any buffered secret bytes.
pub struct PendingSigning {
    snapshot: SharedPreviewSnapshot,
    generation: String,
    tier: SensitivityTier,
    pfx_cached: bool,
    deadline: Arc<ApprovalDeadline>,
    cancel: Arc<AtomicBool>,
    resolved: AtomicBool,
    outcome: Mutex<Option<SigningApprovalOutcome>>,
    notify: Notify,
}

impl Debug for PendingSigning {
    fn fmt(&self, f: &mut Formatter<'_>) -> FmtResult {
        f.write_str("PendingSigning([sign-artifact-v1])")
    }
}

impl PendingSigning {
    pub(super) fn new(
        generation: String,
        context: SigningContext,
        cancel: Arc<AtomicBool>,
    ) -> eyre::Result<Self> {
        let deadline = Arc::new(ApprovalDeadline::signing(context.pfx_cached)?);
        Ok(Self::with_deadline(generation, context, cancel, deadline))
    }

    pub(super) fn with_deadline(
        generation: String,
        context: SigningContext,
        cancel: Arc<AtomicBool>,
        deadline: Arc<ApprovalDeadline>,
    ) -> Self {
        let initial = deadline.snapshot();
        let tier = context.tier;
        let pfx_cached = context.pfx_cached;
        let snapshot = SharedPreviewSnapshot {
            kind: "sign-artifact-v1".into(),
            request_id: uuid::Uuid::new_v4().to_string(),
            started_unix_ms: initial.started_unix_ms,
            expires_unix_ms: initial.expires_unix_ms,
            extension_count: initial.extension_count,
            extension_added_secs: initial.extension_added_secs,
            credential: None,
            update_manifest: None,
            signing: Some(Box::new(context)),
        };
        Self {
            snapshot,
            generation,
            tier,
            pfx_cached,
            deadline,
            cancel,
            resolved: AtomicBool::new(false),
            outcome: Mutex::new(None),
            notify: Notify::new(),
        }
    }

    /// Return the authoritative server deadline shared with the racing desktop signing dialog.
    #[must_use]
    pub fn deadline(&self) -> Arc<ApprovalDeadline> {
        Arc::clone(&self.deadline)
    }

    #[must_use]
    pub fn snapshot(&self) -> SharedPreviewSnapshot {
        let mut snapshot = self.snapshot.clone();
        let timing = self.deadline.snapshot();
        snapshot.started_unix_ms = timing.started_unix_ms;
        snapshot.expires_unix_ms = timing.expires_unix_ms;
        snapshot.extension_count = timing.extension_count;
        snapshot.extension_added_secs = timing.extension_added_secs;
        snapshot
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
    pub const fn tier(&self) -> SensitivityTier {
        self.tier
    }

    #[must_use]
    pub const fn pfx_cached(&self) -> bool {
        self.pfx_cached
    }

    fn terminal(&self) -> Option<SigningApprovalOutcome> {
        if self.cancel.load(Ordering::SeqCst) {
            Some(SigningApprovalOutcome::Cancelled)
        } else if self.deadline.is_expired() {
            Some(SigningApprovalOutcome::TimedOut)
        } else {
            None
        }
    }

    /// Extend the authoritative signing approval deadline by up to `extra` (bounded by server cap),
    /// immediately waking `wait()` and updating both desktop and phone views.
    ///
    /// # Panics
    /// Panics if internal synchronization mutexes are poisoned.
    #[must_use]
    pub fn extend_deadline(&self, extra: Duration) -> Duration {
        if extra.is_zero() || self.resolved.load(Ordering::Acquire) {
            return Duration::ZERO;
        }
        let mut guard = self.outcome.lock().expect("signing outcome lock");
        if self.resolved.load(Ordering::Acquire) || guard.is_some() {
            self.deadline.close();
            return Duration::ZERO;
        }
        if let Some(terminal) = self.terminal() {
            *guard = Some(terminal);
            self.resolved.store(true, Ordering::Release);
            self.deadline.close();
            drop(guard);
            self.notify.notify_waiters();
            return Duration::ZERO;
        }
        let added = self.deadline.extend(extra);
        drop(guard);
        if !added.is_zero() {
            self.notify.notify_waiters();
        }
        added
    }

    /// Returns `true` once a terminal outcome has been recorded or deadline/cancellation elapsed.
    ///
    /// # Panics
    /// Panics if internal synchronization mutexes are poisoned.
    #[must_use]
    pub fn is_resolved(&self) -> bool {
        if self.resolved.load(Ordering::Acquire) {
            return true;
        }
        let mut guard = self.outcome.lock().expect("signing outcome lock");
        if guard.is_none()
            && let Some(terminal) = self.terminal()
        {
            *guard = Some(terminal);
            self.resolved.store(true, Ordering::Release);
            self.deadline.close();
            drop(guard);
            self.notify.notify_waiters();
            return true;
        }
        self.resolved.load(Ordering::Acquire)
    }

    fn try_set_outcome(&self, value: SigningApprovalOutcome) -> bool {
        let mut guard = self.outcome.lock().expect("signing outcome lock");
        if self.resolved.load(Ordering::Acquire) {
            return false;
        }
        if guard.is_none()
            && let Some(terminal) = self.terminal()
        {
            *guard = Some(terminal);
            self.resolved.store(true, Ordering::Release);
            self.deadline.close();
            drop(guard);
            self.notify.notify_waiters();
            return false;
        }
        if guard.is_some() {
            return false;
        }
        *guard = Some(value);
        self.resolved.store(true, Ordering::Release);
        self.deadline.close();
        drop(guard);
        self.notify.notify_waiters();
        true
    }

    /// Resolve this request for desktop 1Password read with the chosen duration.
    pub fn resolve_desktop_read(&self, duration: ApprovalDuration) -> bool {
        self.try_set_outcome(SigningApprovalOutcome::DesktopRead(duration))
    }

    /// Resolve this request with phone-supplied passphrase (and optional encrypted PFX base64).
    pub fn resolve_supplied(
        &self,
        passphrase: Zeroizing<Vec<u8>>,
        pfx_base64: Option<Zeroizing<Vec<u8>>>,
        duration: ApprovalDuration,
    ) -> bool {
        if passphrase.is_empty() || passphrase.len() > MAX_SECRET {
            return false;
        }
        if let Some(ref pfx) = pfx_base64 {
            if pfx.is_empty() || pfx.len() > MAX_SIGNING_PFX_BASE64 {
                return false;
            }
        } else if !self.pfx_cached {
            return false;
        }
        self.try_set_outcome(SigningApprovalOutcome::Supplied {
            passphrase,
            pfx_base64,
            duration,
        })
    }

    /// Resolve this request as explicitly denied across all devices.
    pub fn resolve_denied(&self) -> bool {
        self.try_set_outcome(SigningApprovalOutcome::Denied)
    }

    /// Resolve this request as cancelled across all devices.
    pub fn resolve_cancelled(&self) -> bool {
        self.try_set_outcome(SigningApprovalOutcome::Cancelled)
    }

    /// Force-cancel this pending signing request (for example on phone revocation) and wipe any buffered secret.
    ///
    /// # Panics
    /// Panics if internal synchronization mutexes are poisoned.
    pub fn invalidate(&self) {
        self.cancel.store(true, Ordering::SeqCst);
        let mut guard = self.outcome.lock().expect("signing outcome lock");
        *guard = Some(SigningApprovalOutcome::Cancelled);
        self.resolved.store(true, Ordering::Release);
        self.deadline.close();
        drop(guard);
        self.notify.notify_waiters();
    }

    /// Await and consume the terminal signing approval outcome without duplicating secret buffers.
    ///
    /// Subscribes to authoritative deadline updates so any `+30s` extension from desktop or phone
    /// immediately extends this server wait without timing out on the prior deadline.
    ///
    /// # Panics
    /// Panics if internal synchronization mutexes are poisoned.
    pub async fn wait(&self) -> SigningApprovalOutcome {
        let mut deadline_updates = self.deadline.subscribe();
        loop {
            let notified = self.notify.notified();
            {
                let mut guard = self.outcome.lock().expect("signing outcome lock");
                if guard.is_none()
                    && !self.resolved.load(Ordering::Acquire)
                    && let Some(terminal) = self.terminal()
                {
                    *guard = Some(terminal);
                    self.resolved.store(true, Ordering::Release);
                    self.deadline.close();
                }
                if let Some(outcome) = guard.take() {
                    return outcome;
                }
                if self.resolved.load(Ordering::Acquire) {
                    return SigningApprovalOutcome::Cancelled;
                }
            }
            let remaining = self
                .deadline
                .snapshot()
                .deadline
                .saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                let _ = self.is_resolved();
                let mut guard = self.outcome.lock().expect("signing outcome lock");
                return guard.take().unwrap_or(SigningApprovalOutcome::TimedOut);
            }
            let poll = remaining.min(Duration::from_millis(25));
            tokio::select! {
                () = notified => {}
                _ = deadline_updates.changed() => {}
                () = time::sleep(poll) => {}
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn expire_for_test(&self) {
        self.deadline.expire_monotonic_for_test();
        self.notify.notify_waiters();
    }
}
