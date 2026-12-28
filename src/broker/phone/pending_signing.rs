use super::signing_approval_outcome::SigningApprovalOutcome;
use crate::broker::grants::ApprovalDuration;
use crate::protocol::MAX_SECRET;
use crate::protocol::MAX_SIGNING_PFX_BASE64;
use crate::protocol::SIGNING_APPROVAL_CACHED_TIMEOUT_SECONDS;
use crate::protocol::SIGNING_APPROVAL_UNCACHED_TIMEOUT_SECONDS;
use crate::protocol::SensitivityTier;
use crate::protocol::SharedPreviewSnapshot;
use crate::protocol::SigningContext;
use crate::protocol::wire;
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
    deadline: Mutex<Instant>,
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
        let timeout_secs = if context.pfx_cached {
            SIGNING_APPROVAL_CACHED_TIMEOUT_SECONDS
        } else {
            SIGNING_APPROVAL_UNCACHED_TIMEOUT_SECONDS
        };
        let expires_unix_ms = wire::unix_ms()?
            .checked_add(timeout_secs * 1_000)
            .ok_or_else(|| eyre::eyre!("invalid clock"))?;
        let tier = context.tier;
        let pfx_cached = context.pfx_cached;
        let snapshot = SharedPreviewSnapshot {
            kind: "sign-artifact-v1".into(),
            request_id: uuid::Uuid::new_v4().to_string(),
            expires_unix_ms,
            credential: None,
            update_manifest: None,
            signing: Some(Box::new(context)),
        };
        Ok(Self {
            snapshot,
            generation,
            tier,
            pfx_cached,
            deadline: Mutex::new(Instant::now() + Duration::from_secs(timeout_secs)),
            cancel,
            resolved: AtomicBool::new(false),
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
        } else if Instant::now() >= *self.deadline.lock().expect("signing deadline lock")
            || wire::unix_ms().is_ok_and(|now| now >= self.snapshot.expires_unix_ms)
        {
            Some(SigningApprovalOutcome::TimedOut)
        } else {
            None
        }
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
            drop(guard);
            self.notify.notify_waiters();
            return false;
        }
        if guard.is_some() {
            return false;
        }
        *guard = Some(value);
        self.resolved.store(true, Ordering::Release);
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
        drop(guard);
        self.notify.notify_waiters();
    }

    /// Await and consume the terminal signing approval outcome without duplicating secret buffers.
    ///
    /// # Panics
    /// Panics if internal synchronization mutexes are poisoned.
    pub async fn wait(&self) -> SigningApprovalOutcome {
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
                }
                if let Some(outcome) = guard.take() {
                    return outcome;
                }
                if self.resolved.load(Ordering::Acquire) {
                    return SigningApprovalOutcome::Cancelled;
                }
            }
            let remaining = {
                let deadline = *self.deadline.lock().expect("signing deadline lock");
                deadline.saturating_duration_since(Instant::now())
            };
            if remaining.is_zero() {
                let _ = self.is_resolved();
                let mut guard = self.outcome.lock().expect("signing outcome lock");
                return guard.take().unwrap_or(SigningApprovalOutcome::TimedOut);
            }
            let poll = remaining.min(Duration::from_millis(25));
            let _ = time::timeout(poll, notified).await;
        }
    }

    #[cfg(test)]
    pub(crate) fn expire_for_test(&self) {
        *self.deadline.lock().expect("signing deadline lock") = Instant::now()
            .checked_sub(Duration::from_millis(1))
            .expect("monotonic instant");
        self.notify.notify_waiters();
    }
}
