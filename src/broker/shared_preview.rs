use super::approval_deadline::ApprovalDeadline;
use super::grants::ApprovalDuration;
use crate::protocol::ApprovalPreviewDisposition;
use crate::protocol::FailureKind;
use crate::protocol::MAX_SECRET;
use crate::protocol::SharedPreviewSnapshot;
use crate::protocol::credential_context::CredentialContext;
use crate::protocol::wire;
use std::fmt::Debug;
use std::fmt::Formatter;
use std::fmt::Result as FmtResult;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::OnceLock;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;
use std::time::Duration;
use std::time::Instant;
/// One resident preview. No credential queue, provider, storage, or lease is reachable here.
#[derive(Debug, Default)]
pub struct SharedPreviewHub {
    current: Mutex<Option<Arc<SharedPreview>>>,
}
pub struct SharedPreview {
    snapshot: SharedPreviewSnapshot,
    deadline: Arc<ApprovalDeadline>,
    authorization: Option<Arc<super::credential_grant::CredentialGrant>>,
    resolved_at: Mutex<Option<(u64, Instant)>>,
    cancel: Arc<AtomicBool>,
    outcome: Mutex<Option<ApprovalPreviewDisposition>>,
    supplied: Mutex<Option<zeroize::Zeroizing<Vec<u8>>>>,
    selected_duration: Mutex<ApprovalDuration>,
    supplied_manually: AtomicBool,
    pub provider_requested: AtomicBool,
    pub provider_failed: AtomicBool,
}
impl SharedPreviewHub {
    pub fn resident() -> &'static Self {
        static HUB: OnceLock<SharedPreviewHub> = OnceLock::new();
        HUB.get_or_init(Self::default)
    }
    /// # Errors
    /// Rejects a simultaneous preview or an invalid clock.
    /// # Panics
    /// Panics if another thread poisoned the internal state mutex.
    pub fn begin(&self, cancel: Arc<AtomicBool>) -> eyre::Result<Arc<SharedPreview>> {
        self.begin_context(cancel, None, None)
    }
    /// # Errors
    /// Rejects invalid metadata, unavailable state, cancellation or expiry.
    pub fn begin_credential(
        &self,
        cancel: Arc<AtomicBool>,
        context: CredentialContext,
    ) -> eyre::Result<Arc<SharedPreview>> {
        context.request.validate()?;
        self.begin_context(cancel, Some(context), None)
    }
    pub(crate) fn begin_bound(
        &self,
        cancel: Arc<AtomicBool>,
        context: CredentialContext,
        authorization: Arc<super::credential_grant::CredentialGrant>,
    ) -> eyre::Result<Arc<SharedPreview>> {
        self.begin_context(cancel, Some(context), Some(authorization))
    }
    #[cfg(test)]
    pub(crate) fn begin_credential_with_deadline(
        &self,
        cancel: Arc<AtomicBool>,
        context: CredentialContext,
        deadline: Arc<ApprovalDeadline>,
    ) -> eyre::Result<Arc<SharedPreview>> {
        let mut current = self.current.lock().expect("preview hub lock");
        eyre::ensure!(
            current
                .as_ref()
                .is_none_or(|request| request.outcome().is_some()),
            "preview busy"
        );
        let initial = deadline.snapshot();
        let request = Arc::new(SharedPreview {
            snapshot: SharedPreviewSnapshot {
                kind: "credential-use-v1".into(),
                credential: Some(Box::new(context)),
                update_manifest: None,
                signing: None,
                request_id: uuid::Uuid::new_v4().to_string(),
                started_unix_ms: initial.started_unix_ms,
                expires_unix_ms: initial.expires_unix_ms,
                extension_count: initial.extension_count,
                extension_added_secs: initial.extension_added_secs,
            },
            deadline,
            authorization: None,
            resolved_at: Mutex::new(None),
            cancel,
            outcome: Mutex::new(None),
            supplied: Mutex::new(None),
            selected_duration: Mutex::new(ApprovalDuration::Once15m),
            supplied_manually: AtomicBool::new(false),
            provider_requested: AtomicBool::new(false),
            provider_failed: AtomicBool::new(false),
        });
        *current = Some(Arc::clone(&request));
        Ok(request)
    }
    fn begin_context(
        &self,
        cancel: Arc<AtomicBool>,
        credential: Option<CredentialContext>,
        authorization: Option<Arc<super::credential_grant::CredentialGrant>>,
    ) -> eyre::Result<Arc<SharedPreview>> {
        let mut current = self.current.lock().expect("preview hub lock");
        eyre::ensure!(
            current
                .as_ref()
                .is_none_or(|request| request.outcome().is_some()),
            "preview busy"
        );
        let deadline = Arc::new(ApprovalDeadline::standard_dialog()?);
        let initial = deadline.snapshot();
        let request = Arc::new(SharedPreview {
            snapshot: SharedPreviewSnapshot {
                kind: if credential.is_some() {
                    "credential-use-v1"
                } else {
                    "no-vault-preview-v1"
                }
                .into(),
                credential: credential.map(Box::new),
                update_manifest: None,
                signing: None,
                request_id: uuid::Uuid::new_v4().to_string(),
                started_unix_ms: initial.started_unix_ms,
                expires_unix_ms: initial.expires_unix_ms,
                extension_count: initial.extension_count,
                extension_added_secs: initial.extension_added_secs,
            },
            deadline,
            authorization,
            resolved_at: Mutex::new(None),
            cancel,
            outcome: Mutex::new(None),
            supplied: Mutex::new(None),
            selected_duration: Mutex::new(ApprovalDuration::Once15m),
            supplied_manually: AtomicBool::new(false),
            provider_requested: AtomicBool::new(false),
            provider_failed: AtomicBool::new(false),
        });
        *current = Some(Arc::clone(&request));
        Ok(request)
    }
    /// # Panics
    /// Panics if another thread poisoned the internal state mutex.
    pub fn snapshot(&self) -> Option<SharedPreviewSnapshot> {
        let current = self.current.lock().expect("preview hub lock");
        current
            .as_ref()
            .filter(|request| request.outcome().is_none() && !request.deadline.is_expired())
            .map(|request| request.current_snapshot())
    }
    /// Extend the active request matching `id` by up to `extra` (bounded by server ceiling).
    ///
    /// # Panics
    /// Panics if approval state mutexes are poisoned.
    pub fn extend_deadline(&self, id: &str, extra: Duration) -> bool {
        self.current
            .lock()
            .expect("approval hub lock")
            .as_ref()
            .is_some_and(|r| r.snapshot.request_id == id && !r.extend_deadline(extra).is_zero())
    }
    /// # Errors
    /// Rejects a stale identity, expiry, cancellation, or a second decision.
    /// # Panics
    /// Panics if another thread poisoned the internal state mutex.
    /// # Panics
    /// Panics if approval state mutexes are poisoned.
    pub fn supply(&self, id: &str, bytes: zeroize::Zeroizing<Vec<u8>>) -> bool {
        self.current
            .lock()
            .expect("approval hub lock")
            .as_ref()
            .is_some_and(|r| r.snapshot.request_id == id && r.supply(bytes))
    }
    /// # Panics
    /// Panics if approval state mutexes are poisoned.
    pub fn request_provider(&self, id: &str) -> bool {
        self.current
            .lock()
            .expect("approval hub lock")
            .as_ref()
            .is_some_and(|r| r.snapshot.request_id == id && r.request_provider())
    }
    /// Atomically claim the upstream provider read with the chosen duration for an exact request ID.
    ///
    /// # Panics
    /// Panics if approval state mutexes are poisoned.
    pub fn request_provider_with_duration(&self, id: &str, duration: ApprovalDuration) -> bool {
        self.current
            .lock()
            .expect("approval hub lock")
            .as_ref()
            .is_some_and(|r| {
                r.snapshot.request_id == id && r.request_provider_with_duration(duration)
            })
    }
    /// # Panics
    /// Panics if approval state mutexes are poisoned.
    pub fn cancel_current(&self) {
        if let Some(r) = self.current.lock().expect("approval hub lock").as_ref() {
            r.invalidate();
        }
    }
    /// # Errors
    /// Rejects stale, expired or already resolved requests.
    /// # Panics
    /// Panics on a poisoned approval mutex.
    pub fn decide(&self, id: &str, disposition: ApprovalPreviewDisposition) -> eyre::Result<()> {
        let current = self.current.lock().expect("preview hub lock");
        let request = current
            .as_ref()
            .ok_or_else(|| eyre::eyre!("preview unavailable"))?;
        eyre::ensure!(
            request.snapshot.request_id == id && request.resolve(disposition),
            "preview unavailable"
        );
        Ok(())
    }
}
impl Debug for SharedPreview {
    fn fmt(&self, f: &mut Formatter<'_>) -> FmtResult {
        f.write_str("SharedApproval([redacted])")
    }
}
impl SharedPreview {
    /// Return the shared authoritative server deadline owned by this approval request.
    #[must_use]
    pub fn deadline(&self) -> Arc<ApprovalDeadline> {
        Arc::clone(&self.deadline)
    }

    /// Build a live snapshot reflecting the authoritative server deadline and extension counters.
    #[must_use]
    pub fn current_snapshot(&self) -> SharedPreviewSnapshot {
        let mut snapshot = self.snapshot.clone();
        let timing = self.deadline.snapshot();
        snapshot.started_unix_ms = timing.started_unix_ms;
        snapshot.expires_unix_ms = timing.expires_unix_ms;
        snapshot.extension_count = timing.extension_count;
        snapshot.extension_added_secs = timing.extension_added_secs;
        if let Some(c) = snapshot.credential.as_mut() {
            c.provider_state = if self.provider_failed.load(Ordering::Acquire) {
                "failed"
            } else if self.provider_requested.load(Ordering::Acquire) {
                "waiting"
            } else {
                "idle"
            }
            .into();
        }
        snapshot
    }

    fn terminal(&self) -> Option<ApprovalPreviewDisposition> {
        if self.cancel.load(Ordering::SeqCst) {
            Some(ApprovalPreviewDisposition::Cancelled)
        } else if self.deadline.is_expired() {
            Some(ApprovalPreviewDisposition::TimedOut)
        } else {
            None
        }
    }

    /// Extend the authoritative server deadline by up to `extra`, bounded by
    /// `APPROVAL_DIALOG_MAX_TIMEOUT_SECONDS`. Updates both desktop and phone snapshots atomically.
    ///
    /// # Panics
    /// Panics if internal approval state mutexes are poisoned.
    #[must_use]
    pub fn extend_deadline(&self, extra: Duration) -> Duration {
        if extra.is_zero() {
            return Duration::ZERO;
        }
        let mut outcome = self.outcome.lock().expect("preview outcome lock");
        if outcome.is_none() {
            *outcome = self.terminal();
        }
        if outcome.is_some() {
            self.deadline.close();
            return Duration::ZERO;
        }
        self.deadline.extend(extra)
    }

    /// Whether this approval window can still be extended below the hard server timeout cap.
    ///
    /// # Panics
    /// Panics if internal approval state mutexes are poisoned.
    #[must_use]
    pub fn can_extend_deadline(&self) -> bool {
        let outcome = self.outcome.lock().expect("preview outcome lock");
        outcome.is_none() && self.terminal().is_none() && self.deadline.can_extend()
    }

    /// # Panics
    /// Panics if another thread poisoned the internal state mutex.
    pub fn outcome(&self) -> Option<ApprovalPreviewDisposition> {
        let mut outcome = self.outcome.lock().expect("preview outcome lock");
        if outcome.is_none() {
            *outcome = self.terminal();
            if outcome.is_some() {
                self.deadline.close();
            }
        }
        *outcome
    }
    /// The mutex serializes every device decision with observed cancellation and hard expiry.
    /// # Panics
    /// Panics if another thread poisoned the internal state mutex.
    #[must_use]
    pub fn is_credential(&self) -> bool {
        self.snapshot.credential.is_some()
    }
    #[must_use]
    pub(crate) fn bound_to(&self, grant: &Arc<super::credential_grant::CredentialGrant>) -> bool {
        self.authorization
            .as_ref()
            .is_some_and(|bound| Arc::ptr_eq(bound, grant))
    }
    #[must_use]
    pub fn synthetic_fixture(&self) -> bool {
        self.snapshot
            .credential
            .as_ref()
            .is_some_and(|c| c.synthetic_fixture)
    }
    #[must_use]
    pub fn allows_supply(&self) -> bool {
        self.snapshot.credential.as_ref().is_some_and(|c| c.supply)
    }
    /// Record the desktop user's chosen approval duration before starting provider read.
    ///
    /// Synthetic fixtures always stay at `Once15m`.
    ///
    /// # Panics
    /// Panics if internal approval state mutexes are poisoned.
    pub fn set_selected_duration(&self, duration: ApprovalDuration) {
        if self.synthetic_fixture() {
            return;
        }
        let outcome = self.outcome.lock().expect("approval outcome lock");
        if outcome.is_none() && !self.provider_requested.load(Ordering::Acquire) {
            *self.selected_duration.lock().expect("duration lock") = duration;
        }
    }

    /// Return the effective approval duration (`Once15m` for fixtures and manual supply).
    ///
    /// # Panics
    /// Panics if internal approval state mutexes are poisoned.
    #[must_use]
    pub fn selected_duration(&self) -> ApprovalDuration {
        if self.synthetic_fixture() || self.supplied_manually.load(Ordering::Acquire) {
            return ApprovalDuration::Once15m;
        }
        *self.selected_duration.lock().expect("duration lock")
    }

    /// Whether the credential came from manual entry instead of upstream 1Password read.
    #[must_use]
    pub fn was_manually_supplied(&self) -> bool {
        self.supplied_manually.load(Ordering::Acquire)
    }

    /// # Panics
    /// Panics if approval state mutexes are poisoned.
    pub fn request_provider(&self) -> bool {
        let mut outcome = self.outcome.lock().expect("approval outcome lock");
        if outcome.is_none() {
            *outcome = self.terminal();
        }
        outcome.is_none()
            && self.snapshot.credential.is_some()
            && !self.provider_failed.load(Ordering::Acquire)
            && !self.provider_requested.swap(true, Ordering::AcqRel)
    }
    /// Atomically claim the upstream provider read together with the winning consent duration.
    ///
    /// Only the caller that transitions `provider_requested` from `false` to `true` records
    /// `duration`. Synthetic fixtures always clamp to [`ApprovalDuration::Once15m`].
    ///
    /// # Panics
    /// Panics if approval state mutexes are poisoned.
    pub fn request_provider_with_duration(&self, duration: ApprovalDuration) -> bool {
        let mut outcome = self.outcome.lock().expect("approval outcome lock");
        if outcome.is_none() {
            *outcome = self.terminal();
        }
        if outcome.is_none()
            && self.snapshot.credential.is_some()
            && !self.provider_failed.load(Ordering::Acquire)
            && !self.provider_requested.swap(true, Ordering::AcqRel)
        {
            let effective = if self.synthetic_fixture() {
                ApprovalDuration::Once15m
            } else {
                duration
            };
            *self.selected_duration.lock().expect("duration lock") = effective;
            true
        } else {
            false
        }
    }
    /// # Panics
    /// Panics if approval state mutexes are poisoned.
    pub fn provider_value(&self, bytes: zeroize::Zeroizing<Vec<u8>>) -> bool {
        self.publish_value(bytes, false)
    }
    /// # Panics
    /// Panics if approval state mutexes are poisoned.
    pub fn supply(&self, bytes: zeroize::Zeroizing<Vec<u8>>) -> bool {
        if self.synthetic_fixture()
            && bytes.as_slice() != super::synthetic_credential_fixture::INPUT
        {
            return false;
        }
        self.publish_value(bytes, true)
    }
    fn publish_value(&self, bytes: zeroize::Zeroizing<Vec<u8>>, require_supply: bool) -> bool {
        let mut outcome = self.outcome.lock().expect("approval outcome lock");
        if outcome.is_none() {
            *outcome = self.terminal();
        }
        if outcome.is_some()
            || bytes.is_empty()
            || bytes.len() > MAX_SECRET
            || !self
                .snapshot
                .credential
                .as_ref()
                .is_some_and(|c| !require_supply || c.supply)
        {
            return false;
        }
        let Ok(now) = wire::unix_ms() else {
            return false;
        };
        self.supplied_manually
            .store(require_supply, Ordering::Release);
        *self.resolved_at.lock().expect("resolution lock") = Some((now, Instant::now()));
        *self.supplied.lock().expect("approval secret lock") = Some(bytes);
        *outcome = Some(ApprovalPreviewDisposition::ApprovedTest);
        self.deadline.close();
        true
    }
    /// # Panics
    /// Panics if approval state mutexes are poisoned.
    #[cfg(test)]
    pub(crate) fn expire_original_deadline(&self) {
        self.deadline.expire_monotonic_for_test();
    }
    pub(crate) fn invalidate(&self) {
        self.cancel.store(true, Ordering::SeqCst);
        self.resolve(ApprovalPreviewDisposition::Cancelled);
        self.deadline.close();
        self.clear_value();
    }
    pub(crate) fn resolution_time(&self) -> eyre::Result<(u64, Instant)> {
        self.resolved_at
            .lock()
            .map_err(|_redacted| eyre::eyre!("resolution unavailable"))?
            .ok_or_else(|| eyre::eyre!("resolution unavailable"))
    }
    pub(crate) fn publication_valid(&self) -> eyre::Result<()> {
        eyre::ensure!(
            !self.cancel.load(Ordering::SeqCst),
            FailureKind::RequestCancelled
        );
        self.deadline.ensure_live()?;
        eyre::ensure!(
            self.outcome() == Some(ApprovalPreviewDisposition::ApprovedTest),
            FailureKind::ApprovalUnavailable
        );
        Ok(())
    }
    pub(crate) fn with_publication<T>(
        &self,
        action: impl FnOnce() -> eyre::Result<T>,
    ) -> eyre::Result<T> {
        let checked = || {
            self.publication_valid()?;
            action()
        };
        match &self.authorization {
            Some(grant) => grant.with_valid(checked),
            None => checked(),
        }
    }
    pub(crate) fn clear_value(&self) {
        self.supplied.lock().expect("approval value lock").take();
    }
    /// # Panics
    /// Panics if the approval value mutex is poisoned.
    pub fn take_supply(&self) -> Option<zeroize::Zeroizing<Vec<u8>>> {
        self.supplied.lock().expect("approval secret lock").take()
    }
    /// # Errors
    /// Rejects invalid metadata, unavailable state, cancellation or expiry.
    /// # Panics
    /// Panics on a poisoned approval mutex.
    pub fn resolve(&self, disposition: ApprovalPreviewDisposition) -> bool {
        if !matches!(
            disposition,
            ApprovalPreviewDisposition::ApprovedTest
                | ApprovalPreviewDisposition::DeniedTest
                | ApprovalPreviewDisposition::Cancelled
                | ApprovalPreviewDisposition::TimedOut
                | ApprovalPreviewDisposition::Unavailable
        ) {
            return false;
        }
        if self.is_credential() && disposition == ApprovalPreviewDisposition::ApprovedTest {
            return false;
        }
        let mut outcome = self.outcome.lock().expect("preview outcome lock");
        if outcome.is_none() {
            *outcome = self.terminal();
        }
        if outcome.is_some() {
            self.deadline.close();
            return false;
        }
        *outcome = Some(disposition);
        self.deadline.close();
        true
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::APPROVAL_DIALOG_MAX_TIMEOUT_SECONDS;
    use crate::protocol::APPROVAL_DIALOG_TIMEOUT_SECONDS;
    use std::sync::Barrier;
    use std::thread;
    #[test]
    fn winner_cannot_publish_after_original_wall_deadline() {
        let hub = SharedPreviewHub::default();
        let request = hub.begin(Arc::new(AtomicBool::new(false))).unwrap();
        assert!(request.resolve(ApprovalPreviewDisposition::ApprovedTest));
        drop(hub);
        request.deadline.expire_wall_clock_for_test();
        assert!(Instant::now() < request.deadline.snapshot().deadline);
        let mut called = false;
        assert!(
            request
                .with_publication(|| {
                    called = true;
                    Ok(())
                })
                .is_err()
        );
        assert!(!called);
    }
    #[test]
    fn simultaneous_devices_have_one_winner_and_stale_ids_fail() {
        let hub = Arc::new(SharedPreviewHub::default());
        let request = hub.begin(Arc::new(AtomicBool::new(false))).unwrap();
        let id = hub.snapshot().unwrap().request_id;
        let barrier = Arc::new(Barrier::new(3));
        let handles: Vec<_> = [
            ApprovalPreviewDisposition::ApprovedTest,
            ApprovalPreviewDisposition::DeniedTest,
        ]
        .into_iter()
        .map(|decision| {
            let hub = Arc::clone(&hub);
            let id = id.clone();
            let barrier = Arc::clone(&barrier);
            thread::spawn(move || {
                barrier.wait();
                hub.decide(&id, decision).is_ok()
            })
        })
        .collect();
        barrier.wait();
        assert_eq!(
            handles
                .into_iter()
                .filter_map(|handle| handle.join().ok())
                .filter(|won| *won)
                .count(),
            1
        );
        assert!(request.outcome().is_some());
        assert!(hub.snapshot().is_none());
        let next = hub.begin(Arc::new(AtomicBool::new(false))).unwrap();
        assert!(
            hub.decide(&id, ApprovalPreviewDisposition::ApprovedTest)
                .is_err()
        );
        assert!(next.outcome().is_none());
    }
    #[test]
    fn disconnect_cancellation_and_expiry_reject_late_approval() {
        let hub = SharedPreviewHub::default();
        let cancel = Arc::new(AtomicBool::new(false));
        let request = hub.begin(Arc::clone(&cancel)).unwrap();
        let id = hub.snapshot().unwrap().request_id;
        cancel.store(true, Ordering::SeqCst);
        assert!(
            hub.decide(&id, ApprovalPreviewDisposition::ApprovedTest)
                .is_err()
        );
        assert_eq!(
            request.outcome(),
            Some(ApprovalPreviewDisposition::Cancelled)
        );
        assert!(hub.snapshot().is_none());
        let expired = hub.begin(Arc::new(AtomicBool::new(false))).unwrap();
        expired.deadline.expire_monotonic_for_test();
        assert!(!expired.resolve(ApprovalPreviewDisposition::ApprovedTest));
        assert_eq!(
            expired.outcome(),
            Some(ApprovalPreviewDisposition::TimedOut)
        );
    }
    #[test]
    fn authoritative_deadline_extension_syncs_phone_snapshot_and_enforces_hard_cap() {
        let hub = SharedPreviewHub::default();
        let request = hub.begin(Arc::new(AtomicBool::new(false))).unwrap();
        let initial_snapshot = hub.snapshot().unwrap();
        let initial_deadline = request.deadline.snapshot().deadline;

        assert!(request.can_extend_deadline());
        assert_eq!(initial_snapshot.extension_count, 0);
        assert_eq!(initial_snapshot.extension_added_secs, 0);
        assert!(initial_snapshot.started_unix_ms > 0);

        let first = request.extend_deadline(Duration::from_secs(30));
        assert_eq!(first, Duration::from_secs(30));
        assert_eq!(
            request.deadline.snapshot().deadline,
            initial_deadline + Duration::from_secs(30)
        );
        // Phone snapshot immediately reflects the authoritative extended deadline & counters.
        let synced = hub.snapshot().unwrap();
        assert_eq!(synced.started_unix_ms, initial_snapshot.started_unix_ms);
        assert_eq!(
            synced.expires_unix_ms,
            initial_snapshot.expires_unix_ms + 30_000
        );
        assert_eq!(synced.extension_count, 1);
        assert_eq!(synced.extension_added_secs, 30);

        // Extending past the hard cap clamps cleanly and disables further extensions.
        let rest = request.extend_deadline(Duration::from_secs(600));
        assert_eq!(
            rest,
            Duration::from_secs(
                APPROVAL_DIALOG_MAX_TIMEOUT_SECONDS - APPROVAL_DIALOG_TIMEOUT_SECONDS - 30
            )
        );
        assert!(!request.can_extend_deadline());
        assert_eq!(
            request.extend_deadline(Duration::from_secs(30)),
            Duration::ZERO
        );
        let capped = hub.snapshot().unwrap();
        assert_eq!(capped.extension_count, 2);
        assert_eq!(
            capped.extension_added_secs,
            APPROVAL_DIALOG_MAX_TIMEOUT_SECONDS - APPROVAL_DIALOG_TIMEOUT_SECONDS
        );
        assert_eq!(
            capped.expires_unix_ms,
            initial_snapshot.started_unix_ms + APPROVAL_DIALOG_MAX_TIMEOUT_SECONDS * 1_000
        );
    }
    #[test]
    fn extended_request_stays_live_for_phone_and_desktop_past_original_deadline() {
        let now = wire::unix_ms().unwrap();
        let started_instant = Instant::now()
            .checked_sub(Duration::from_secs(61))
            .unwrap_or_else(Instant::now);
        let started_unix_ms = now.saturating_sub(61_000);
        let deadline = Arc::new(
            ApprovalDeadline::from_parts(
                started_instant,
                started_unix_ms,
                Duration::from_secs(60),
                Duration::from_secs(APPROVAL_DIALOG_MAX_TIMEOUT_SECONDS),
            )
            .unwrap(),
        );
        // Simulate an extension that occurred before the original 60s expired.
        let fresh = Arc::new(
            ApprovalDeadline::from_parts(
                Instant::now(),
                now,
                Duration::from_secs(1),
                Duration::from_secs(APPROVAL_DIALOG_MAX_TIMEOUT_SECONDS),
            )
            .unwrap(),
        );
        assert_eq!(
            fresh.extend(Duration::from_secs(30)),
            Duration::from_secs(30)
        );
        assert!(deadline.is_expired());
        let initial = fresh.snapshot();
        let request = Arc::new(SharedPreview {
            snapshot: SharedPreviewSnapshot {
                kind: "no-vault-preview-v1".into(),
                credential: None,
                update_manifest: None,
                signing: None,
                request_id: uuid::Uuid::new_v4().to_string(),
                started_unix_ms: initial.started_unix_ms,
                expires_unix_ms: initial.expires_unix_ms,
                extension_count: initial.extension_count,
                extension_added_secs: initial.extension_added_secs,
            },
            deadline: fresh,
            authorization: None,
            resolved_at: Mutex::new(None),
            cancel: Arc::new(AtomicBool::new(false)),
            outcome: Mutex::new(None),
            supplied: Mutex::new(None),
            selected_duration: Mutex::new(ApprovalDuration::Once15m),
            supplied_manually: AtomicBool::new(false),
            provider_requested: AtomicBool::new(false),
            provider_failed: AtomicBool::new(false),
        });
        let hub = SharedPreviewHub::default();
        *hub.current.lock().unwrap() = Some(Arc::clone(&request));
        let snap = hub
            .snapshot()
            .expect("extended snapshot stays live on phone");
        assert_eq!(snap.extension_count, 1);
        assert_eq!(snap.extension_added_secs, 30);
        assert!(request.outcome().is_none());
        assert!(request.resolve(ApprovalPreviewDisposition::ApprovedTest));
        request.publication_valid().unwrap();
    }
    #[test]
    fn close_is_local_and_process_replacement_has_no_pending_state() {
        let hub = SharedPreviewHub::default();
        let request = hub.begin(Arc::new(AtomicBool::new(false))).unwrap();
        assert!(!request.resolve(ApprovalPreviewDisposition::Closed));
        assert!(hub.snapshot().is_some());
        assert!(SharedPreviewHub::default().snapshot().is_none());
        assert!(request.resolve(ApprovalPreviewDisposition::DeniedTest));
        assert!(!request.resolve(ApprovalPreviewDisposition::ApprovedTest));
    }
}
