use crate::broker::approval_deadline::ApprovalDeadline;
use crate::broker::approval_deadline_snapshot::ApprovalDeadlineSnapshot;
use crate::broker::work_guard::WorkGuard;
use crate::broker::work_kind::WorkKind;
use crate::protocol::FailureKind;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;
use std::time::Duration;
#[cfg(test)]
use std::time::Instant;
#[derive(Debug)]
pub(crate) struct ApprovalDialogState {
    pub work: Option<WorkGuard>,
    pub dialog: Mutex<Option<WorkGuard>>,
    pub cancel: Arc<AtomicBool>,
    pub timed_out: AtomicBool,
    pub deadline: Arc<ApprovalDeadline>,
}
impl ApprovalDialogState {
    #[must_use]
    pub fn with_deadline(
        work: Option<WorkGuard>,
        cancel: Arc<AtomicBool>,
        deadline: Arc<ApprovalDeadline>,
    ) -> Self {
        Self {
            work,
            dialog: Mutex::new(None),
            cancel,
            timed_out: AtomicBool::new(false),
            deadline,
        }
    }

    #[cfg(test)]
    #[must_use]
    pub fn new(work: Option<WorkGuard>, cancel: Arc<AtomicBool>, started: Instant) -> Self {
        let deadline = Arc::new(
            ApprovalDeadline::standard_dialog_at(started)
                .expect("wall clock available for approval dialog state"),
        );
        Self::with_deadline(work, cancel, deadline)
    }

    pub fn created(&self) {
        if let Some(work) = &self.work {
            let mut dialog = self.dialog.lock().expect("dialog state lock");
            if dialog.is_none() {
                *dialog = Some(work.phase(WorkKind::Dialog));
            }
        }
    }
    pub fn destroyed(&self) {
        self.dialog.lock().expect("dialog state lock").take();
    }

    /// Return the live authoritative server deadline snapshot.
    #[must_use]
    pub fn deadline_snapshot(&self) -> ApprovalDeadlineSnapshot {
        self.deadline.snapshot()
    }

    /// Extend the active authoritative deadline by up to `extra`, clamped to `max_deadline`.
    #[must_use]
    pub fn extend_timeout(&self, extra: Duration) -> Duration {
        if extra.is_zero()
            || self.cancel.load(Ordering::SeqCst)
            || self.timed_out.load(Ordering::SeqCst)
        {
            return Duration::ZERO;
        }
        if self.deadline.is_expired() {
            self.timed_out.store(true, Ordering::SeqCst);
            return Duration::ZERO;
        }
        self.deadline.extend(extra)
    }

    #[must_use]
    pub fn can_extend_timeout(&self) -> bool {
        if self.cancel.load(Ordering::SeqCst) || self.timed_out.load(Ordering::SeqCst) {
            return false;
        }
        self.deadline.can_extend()
    }

    pub fn should_close(&self, milliseconds: usize) -> bool {
        if self.cancel.load(Ordering::SeqCst) {
            return true;
        }
        let elapsed_ms = u64::try_from(milliseconds).unwrap_or(u64::MAX);
        if elapsed_ms >= self.deadline.current_limit_ms() || self.deadline.is_expired() {
            self.timed_out.store(true, Ordering::SeqCst);
            return true;
        }
        false
    }
    /// Cancellation and the hard deadline always precede presentation work.
    pub fn on_timer(&self, milliseconds: usize, attention: impl FnOnce()) -> bool {
        if self.should_close(milliseconds) {
            return true;
        }
        attention();
        false
    }
    pub fn result(&self, approved: bool) -> eyre::Result<bool> {
        eyre::ensure!(
            !self.cancel.load(Ordering::SeqCst),
            FailureKind::RequestCancelled
        );
        eyre::ensure!(
            !self.timed_out.load(Ordering::SeqCst) && !self.deadline.is_expired(),
            FailureKind::ApprovalTimedOut
        );
        Ok(approved)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::broker::preferences::APPROVAL_DIALOG_EXTENSION_STEP_SECONDS;
    use crate::broker::preferences::APPROVAL_DIALOG_MAX_TIMEOUT_SECONDS;
    use crate::broker::preferences::APPROVAL_DIALOG_TIMEOUT_SECONDS;
    use crate::broker::work_state::WorkState;
    use crate::platform::approval_dialog_model::MAX_TOTAL_TIMEOUT_MS;
    use crate::protocol::wire;
    use std::cell::Cell;
    fn timer_state(deadline: Instant) -> ApprovalDialogState {
        let now = Instant::now();
        let auth = Arc::new(
            ApprovalDeadline::from_parts(
                now,
                wire::unix_ms().unwrap(),
                Duration::from_secs(APPROVAL_DIALOG_TIMEOUT_SECONDS),
                Duration::from_secs(APPROVAL_DIALOG_MAX_TIMEOUT_SECONDS),
            )
            .unwrap(),
        );
        if deadline <= now {
            auth.expire_monotonic_for_test();
        }
        ApprovalDialogState::with_deadline(None, Arc::new(AtomicBool::new(false)), auth)
    }
    #[test]
    fn cancellation_precedes_timer_attention() {
        let state =
            timer_state(Instant::now() + Duration::from_secs(APPROVAL_DIALOG_TIMEOUT_SECONDS));
        state.cancel.store(true, Ordering::SeqCst);
        assert!(state.on_timer(1, || panic!("cancelled dialog must not request attention")));
        assert!(!state.timed_out.load(Ordering::SeqCst));
    }
    #[test]
    fn elapsed_hard_deadline_precedes_timer_attention() {
        let state = timer_state(
            Instant::now()
                .checked_sub(Duration::from_millis(1))
                .unwrap(),
        );
        assert!(state.on_timer(1, || panic!("expired dialog must not request attention")));
        assert!(state.timed_out.load(Ordering::SeqCst));
    }
    #[test]
    fn native_timer_limit_precedes_attention_even_if_deadline_has_not_elapsed() {
        let state = timer_state(Instant::now() + Duration::from_mins(1));
        assert!(state.on_timer(60_000, || panic!(
            "expired native timer must not request attention"
        )));
        assert!(state.timed_out.load(Ordering::SeqCst));
    }
    #[test]
    fn eligible_timer_runs_attention_without_closing() {
        let state = timer_state(Instant::now() + Duration::from_mins(1));
        let called = Cell::new(false);
        assert!(!state.on_timer(1, || called.set(true)));
        assert!(called.get());
    }
    #[test]
    fn timer_and_user_denial_are_distinct_and_cancellation_never_approves() {
        let state = timer_state(Instant::now() + Duration::from_mins(1));
        assert!(!state.should_close(59_999));
        assert!(!state.result(false).unwrap());
        assert!(state.should_close(60_000));
        assert_eq!(
            state
                .result(false)
                .unwrap_err()
                .downcast_ref::<FailureKind>(),
            Some(&FailureKind::ApprovalTimedOut)
        );
        state.cancel.store(true, Ordering::SeqCst);
        assert_eq!(
            state
                .result(true)
                .unwrap_err()
                .downcast_ref::<FailureKind>(),
            Some(&FailureKind::RequestCancelled)
        );
    }
    #[test]
    fn delayed_native_timer_cannot_approve_after_the_hard_deadline() {
        let state = timer_state(
            Instant::now()
                .checked_sub(Duration::from_millis(1))
                .unwrap(),
        );
        assert_eq!(
            state
                .result(true)
                .unwrap_err()
                .downcast_ref::<FailureKind>(),
            Some(&FailureKind::ApprovalTimedOut)
        );
    }
    #[test]
    fn extending_timeout_advances_deadline_and_limit_up_to_hard_ceiling() {
        let state =
            ApprovalDialogState::new(None, Arc::new(AtomicBool::new(false)), Instant::now());
        assert!(state.can_extend_timeout());
        let step = Duration::from_secs(APPROVAL_DIALOG_EXTENSION_STEP_SECONDS);
        assert_eq!(state.extend_timeout(step), step);
        assert!(!state.should_close(60_000));
        assert!(!state.should_close(89_999));
        assert!(state.should_close(90_000));
        // Once timed_out is latched, extension is rejected.
        assert!(!state.can_extend_timeout());
        assert_eq!(state.extend_timeout(step), Duration::ZERO);

        let fresh =
            ApprovalDialogState::new(None, Arc::new(AtomicBool::new(false)), Instant::now());
        let mut total_added = Duration::ZERO;
        while fresh.can_extend_timeout() {
            let added = fresh.extend_timeout(step);
            assert!(!added.is_zero());
            total_added += added;
        }
        assert_eq!(
            total_added,
            Duration::from_secs(
                APPROVAL_DIALOG_MAX_TIMEOUT_SECONDS - APPROVAL_DIALOG_TIMEOUT_SECONDS
            )
        );
        assert_eq!(fresh.extend_timeout(step), Duration::ZERO);
        assert!(!fresh.should_close(usize::try_from(MAX_TOTAL_TIMEOUT_MS - 1).unwrap()));
        assert!(fresh.should_close(usize::try_from(MAX_TOTAL_TIMEOUT_MS).unwrap()));
    }
    #[test]
    fn actual_dialog_lifecycle_and_late_blocking_teardown_remain_visible() {
        use crate::broker::work_kind::WorkKind;
        let activity = Arc::new(WorkState::default());
        let request = activity.request().unwrap();
        let state = ApprovalDialogState::new(
            Some(request.phase(WorkKind::Approval)),
            Arc::new(AtomicBool::new(false)),
            Instant::now(),
        );
        assert_eq!(activity.snapshot().counts[WorkKind::Dialog as usize], 0);
        state.created();
        state.created();
        assert_eq!(activity.snapshot().counts[WorkKind::Dialog as usize], 1);
        state.cancel.store(true, Ordering::SeqCst);
        drop(request);
        assert_eq!(
            activity
                .admit_stop(false, false, false)
                .unwrap_err()
                .downcast_ref::<FailureKind>(),
            Some(&FailureKind::ShutdownBlocked),
            "dropping an async request must not hide its still-open blocking dialog"
        );
        state.destroyed();
        state.destroyed();
        assert_eq!(activity.snapshot().counts[WorkKind::Dialog as usize], 0);
        assert_eq!(
            activity
                .admit_stop(false, false, false)
                .unwrap_err()
                .downcast_ref::<FailureKind>(),
            Some(&FailureKind::ShutdownBlocked),
            "blocking approval teardown is still work"
        );
        drop(state);
        activity.admit_stop(false, false, false).unwrap();
    }
}
