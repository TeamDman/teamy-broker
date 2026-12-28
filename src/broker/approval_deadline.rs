use super::approval_deadline_snapshot::ApprovalDeadlineSnapshot;
use crate::protocol::APPROVAL_DIALOG_MAX_TIMEOUT_SECONDS;
use crate::protocol::APPROVAL_DIALOG_TIMEOUT_SECONDS;
use crate::protocol::FailureKind;
use crate::protocol::SIGNING_APPROVAL_CACHED_TIMEOUT_SECONDS;
use crate::protocol::SIGNING_APPROVAL_UNCACHED_TIMEOUT_SECONDS;
use crate::protocol::wire;
use std::fmt::Debug;
use std::fmt::Formatter;
use std::fmt::Result as FmtResult;
use std::sync::Mutex;
use std::time::Duration;
use std::time::Instant;
use tokio::sync::watch;

/// Single server-owned authoritative deadline shared across the broker session, desktop dialog,
/// and paired phone snapshots.
///
/// Extensions advance both the monotonic `Instant` deadline and the wall-clock `expires_unix_ms`
/// atomically under one mutex and broadcast the updated [`ApprovalDeadlineSnapshot`] over a
/// `tokio::sync::watch` channel so waiters and UIs never drift.
pub struct ApprovalDeadline {
    state: Mutex<ApprovalDeadlineSnapshot>,
    updates: watch::Sender<ApprovalDeadlineSnapshot>,
}

impl Debug for ApprovalDeadline {
    fn fmt(&self, f: &mut Formatter<'_>) -> FmtResult {
        f.write_str("ApprovalDeadline([authoritative])")
    }
}

impl ApprovalDeadline {
    /// Create a new authoritative deadline starting now with `initial_duration` and hard ceiling `max_duration`.
    ///
    /// # Errors
    /// Fails if the system wall clock is unavailable or overflows, or if `max_duration < initial_duration`.
    pub fn new(initial_duration: Duration, max_duration: Duration) -> eyre::Result<Self> {
        Self::from_parts(
            Instant::now(),
            wire::unix_ms()?,
            initial_duration,
            max_duration,
        )
    }

    /// Create an authoritative deadline from an explicit start instant and Unix millisecond timestamp.
    ///
    /// # Errors
    /// Fails if `max_duration < initial_duration` or wall-clock expiration overflows.
    pub fn from_parts(
        started_instant: Instant,
        started_unix_ms: u64,
        initial_duration: Duration,
        max_duration: Duration,
    ) -> eyre::Result<Self> {
        eyre::ensure!(
            max_duration >= initial_duration,
            "max approval duration must be at least initial duration"
        );
        let initial_ms = u64::try_from(initial_duration.as_millis())
            .map_err(|_overflow| eyre::eyre!("invalid approval duration"))?;
        let expires_unix_ms = started_unix_ms
            .checked_add(initial_ms)
            .ok_or_else(|| eyre::eyre!("invalid clock"))?;
        let snapshot = ApprovalDeadlineSnapshot {
            started_instant,
            started_unix_ms,
            expires_unix_ms,
            deadline: started_instant + initial_duration,
            max_deadline: started_instant + max_duration,
            initial_duration,
            max_duration,
            extension_count: 0,
            extension_added_secs: 0,
            closed: false,
        };
        let (updates, _rx) = watch::channel(snapshot);
        Ok(Self {
            state: Mutex::new(snapshot),
            updates,
        })
    }

    /// Standard 60-second approval deadline extendable up to `APPROVAL_DIALOG_MAX_TIMEOUT_SECONDS`.
    ///
    /// # Errors
    /// Fails if the wall clock is unavailable.
    pub fn standard_dialog() -> eyre::Result<Self> {
        Self::new(
            Duration::from_secs(APPROVAL_DIALOG_TIMEOUT_SECONDS),
            Duration::from_secs(APPROVAL_DIALOG_MAX_TIMEOUT_SECONDS),
        )
    }

    /// Standard approval deadline anchored to an explicit monotonic start instant.
    ///
    /// # Errors
    /// Fails if the wall clock is unavailable.
    pub fn standard_dialog_at(started_instant: Instant) -> eyre::Result<Self> {
        Self::from_parts(
            started_instant,
            wire::unix_ms()?,
            Duration::from_secs(APPROVAL_DIALOG_TIMEOUT_SECONDS),
            Duration::from_secs(APPROVAL_DIALOG_MAX_TIMEOUT_SECONDS),
        )
    }

    /// Signing approval deadline (120s cached PFX / 180s cold cache), extendable up to
    /// `APPROVAL_DIALOG_MAX_TIMEOUT_SECONDS`.
    ///
    /// # Errors
    /// Fails if the wall clock is unavailable.
    pub fn signing(pfx_cached: bool) -> eyre::Result<Self> {
        let initial_secs = if pfx_cached {
            SIGNING_APPROVAL_CACHED_TIMEOUT_SECONDS
        } else {
            SIGNING_APPROVAL_UNCACHED_TIMEOUT_SECONDS
        };
        Self::new(
            Duration::from_secs(initial_secs),
            Duration::from_secs(APPROVAL_DIALOG_MAX_TIMEOUT_SECONDS),
        )
    }

    /// Fixed non-extendable deadline (used for hardware update co-signing).
    ///
    /// # Errors
    /// Fails if the wall clock is unavailable.
    pub fn fixed(duration: Duration) -> eyre::Result<Self> {
        Self::new(duration, duration)
    }

    /// Return an atomic point-in-time snapshot of the deadline state.
    ///
    /// # Panics
    /// Panics if the internal mutex is poisoned.
    #[must_use]
    pub fn snapshot(&self) -> ApprovalDeadlineSnapshot {
        *self.state.lock().expect("approval deadline lock")
    }

    /// Subscribe to immediate updates whenever the deadline is extended or closed.
    #[must_use]
    pub fn subscribe(&self) -> watch::Receiver<ApprovalDeadlineSnapshot> {
        self.updates.subscribe()
    }

    /// Whether either the monotonic deadline or wall-clock `expires_unix_ms` has elapsed.
    ///
    /// # Panics
    /// Panics if the internal mutex is poisoned.
    #[must_use]
    pub fn is_expired(&self) -> bool {
        let state = *self.state.lock().expect("approval deadline lock");
        Instant::now() >= state.deadline
            || wire::unix_ms().is_ok_and(|now| now >= state.expires_unix_ms)
    }

    /// Ensure both monotonic and wall-clock deadlines are still live (failing closed on clock errors).
    ///
    /// # Errors
    /// Returns [`FailureKind::ApprovalTimedOut`] once expired or an error if wall time is unavailable.
    ///
    /// # Panics
    /// Panics if the internal mutex is poisoned.
    pub fn ensure_live(&self) -> eyre::Result<()> {
        let state = *self.state.lock().expect("approval deadline lock");
        let now_unix = wire::unix_ms()?;
        eyre::ensure!(
            Instant::now() < state.deadline && now_unix < state.expires_unix_ms,
            FailureKind::ApprovalTimedOut
        );
        Ok(())
    }

    /// Whether this deadline can still be extended below its hard ceiling.
    ///
    /// # Panics
    /// Panics if the internal mutex is poisoned.
    #[must_use]
    pub fn can_extend(&self) -> bool {
        let state = *self.state.lock().expect("approval deadline lock");
        let now = Instant::now();
        state.can_extend_at(now)
            && wire::unix_ms().is_ok_and(|now_unix| now_unix < state.expires_unix_ms)
    }

    /// Whole microseconds remaining until the authoritative deadline (`0` once expired).
    ///
    /// # Panics
    /// Panics if the internal mutex is poisoned.
    #[must_use]
    pub fn remaining_us(&self) -> u64 {
        self.snapshot().remaining_us_at(Instant::now())
    }

    /// Total elapsed millisecond limit including all granted extensions.
    ///
    /// # Panics
    /// Panics if the internal mutex is poisoned.
    #[must_use]
    pub fn current_limit_ms(&self) -> u64 {
        self.snapshot().current_limit_ms()
    }

    /// Atomically extend the authoritative deadline by up to `extra`, clamped to `max_deadline`,
    /// and notify all subscribers.
    ///
    /// Returns the actual duration added (`Duration::ZERO` if closed, expired, or already at cap).
    ///
    /// # Panics
    /// Panics if the internal mutex is poisoned.
    #[must_use]
    pub fn extend(&self, extra: Duration) -> Duration {
        if extra.is_zero() {
            return Duration::ZERO;
        }
        let mut state = self.state.lock().expect("approval deadline lock");
        if state.closed {
            return Duration::ZERO;
        }
        let now = Instant::now();
        if now >= state.deadline
            || wire::unix_ms().is_ok_and(|now_unix| now_unix >= state.expires_unix_ms)
        {
            return Duration::ZERO;
        }
        let next = (state.deadline + extra).min(state.max_deadline);
        let added = next.saturating_duration_since(state.deadline);
        if added.is_zero() {
            return Duration::ZERO;
        }
        let added_ms = u64::try_from(added.as_millis()).unwrap_or(0);
        if added_ms == 0 {
            return Duration::ZERO;
        }
        let added_secs = added_ms.div_ceil(1_000);
        state.deadline = next;
        state.expires_unix_ms = state.expires_unix_ms.saturating_add(added_ms);
        state.extension_count = state.extension_count.saturating_add(1);
        state.extension_added_secs = state.extension_added_secs.saturating_add(added_secs);
        let updated = *state;
        self.updates.send_replace(updated);
        added
    }

    /// Seal this deadline against any further extensions once its request resolves, waking waiters.
    ///
    /// # Panics
    /// Panics if the internal mutex is poisoned.
    pub fn close(&self) {
        let mut state = self.state.lock().expect("approval deadline lock");
        if !state.closed {
            state.closed = true;
            let updated = *state;
            self.updates.send_replace(updated);
        }
    }

    #[cfg(test)]
    pub(crate) fn expire_monotonic_for_test(&self) {
        let mut state = self.state.lock().expect("approval deadline lock");
        state.deadline = Instant::now()
            .checked_sub(Duration::from_millis(1))
            .expect("monotonic instant");
        let updated = *state;
        self.updates.send_replace(updated);
    }

    #[cfg(test)]
    pub(crate) fn expire_wall_clock_for_test(&self) {
        let mut state = self.state.lock().expect("approval deadline lock");
        state.expires_unix_ms = 0;
        let updated = *state;
        self.updates.send_replace(updated);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::APPROVAL_DIALOG_EXTENSION_STEP_SECONDS;

    #[test]
    fn extend_advances_monotonic_and_wall_clock_updates_subscribers_and_respects_cap() {
        let deadline = ApprovalDeadline::signing(false).unwrap();
        let mut rx = deadline.subscribe();
        let initial = deadline.snapshot();
        assert_eq!(initial.extension_count, 0);
        assert_eq!(initial.extension_added_secs, 0);
        assert_eq!(
            initial.expires_unix_ms,
            initial.started_unix_ms + SIGNING_APPROVAL_UNCACHED_TIMEOUT_SECONDS * 1_000
        );
        assert!(deadline.can_extend());

        let step = Duration::from_secs(APPROVAL_DIALOG_EXTENSION_STEP_SECONDS);
        let added = deadline.extend(step);
        assert_eq!(added, step);
        assert!(rx.has_changed().unwrap());
        let after = *rx.borrow_and_update();
        assert_eq!(after.extension_count, 1);
        assert_eq!(after.extension_added_secs, 30);
        assert_eq!(after.expires_unix_ms, initial.expires_unix_ms + 30_000);
        assert_eq!(after.deadline, initial.deadline + step);

        // Extend repeatedly until reaching 300s ceiling (180 + 4 * 30 = 300).
        for count in 2..=4 {
            assert_eq!(deadline.extend(step), step);
            let snap = deadline.snapshot();
            assert_eq!(snap.extension_count, count);
            assert_eq!(snap.extension_added_secs, u64::from(count) * 30);
        }
        assert!(!deadline.can_extend());
        assert_eq!(deadline.extend(step), Duration::ZERO);
        let final_snap = deadline.snapshot();
        assert_eq!(
            final_snap.expires_unix_ms,
            initial.started_unix_ms + APPROVAL_DIALOG_MAX_TIMEOUT_SECONDS * 1_000
        );
    }

    #[test]
    fn close_and_expiry_reject_further_extensions() {
        let deadline = ApprovalDeadline::standard_dialog().unwrap();
        deadline.close();
        assert!(!deadline.can_extend());
        assert_eq!(deadline.extend(Duration::from_secs(30)), Duration::ZERO);
        // Closing does not artificially expire an approved deadline before its time.
        assert!(!deadline.is_expired());
        deadline.ensure_live().unwrap();

        let expired = ApprovalDeadline::standard_dialog().unwrap();
        expired.expire_monotonic_for_test();
        assert!(expired.is_expired());
        assert!(!expired.can_extend());
        assert_eq!(expired.extend(Duration::from_secs(30)), Duration::ZERO);
    }

    #[test]
    fn fixed_deadline_never_extends() {
        let fixed = ApprovalDeadline::fixed(Duration::from_secs(60)).unwrap();
        assert!(!fixed.can_extend());
        assert_eq!(fixed.extend(Duration::from_secs(30)), Duration::ZERO);
    }
}
