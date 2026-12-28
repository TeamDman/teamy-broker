use super::approval_dialog_model::MAX_TOTAL_TIMEOUT_MS;
use super::approval_dialog_model::TOTAL_TIMEOUT_MS;
use crate::broker::preferences::APPROVAL_DIALOG_MAX_TIMEOUT_SECONDS;
use crate::broker::preferences::APPROVAL_DIALOG_TIMEOUT_SECONDS;
use crate::broker::work_guard::WorkGuard;
use crate::broker::work_kind::WorkKind;
use crate::protocol::FailureKind;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;
use std::time::Duration;
use std::time::Instant;
#[derive(Debug)]
pub(crate) struct ApprovalDialogState {
    pub work: Option<WorkGuard>,
    pub dialog: Mutex<Option<WorkGuard>>,
    pub cancel: Arc<AtomicBool>,
    pub timed_out: AtomicBool,
    pub deadline: Mutex<Instant>,
    pub max_deadline: Instant,
    pub limit_ms: AtomicU64,
    pub max_limit_ms: u64,
}
impl ApprovalDialogState {
    #[must_use]
    pub fn new(work: Option<WorkGuard>, cancel: Arc<AtomicBool>, started: Instant) -> Self {
        Self {
            work,
            dialog: Mutex::new(None),
            cancel,
            timed_out: AtomicBool::new(false),
            deadline: Mutex::new(started + Duration::from_secs(APPROVAL_DIALOG_TIMEOUT_SECONDS)),
            max_deadline: started + Duration::from_secs(APPROVAL_DIALOG_MAX_TIMEOUT_SECONDS),
            limit_ms: AtomicU64::new(TOTAL_TIMEOUT_MS),
            max_limit_ms: MAX_TOTAL_TIMEOUT_MS,
        }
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

    /// Extend the active approval deadline by up to `extra`, clamped to `max_deadline`.
    #[must_use]
    pub fn extend_timeout(&self, extra: Duration) -> Duration {
        if extra.is_zero()
            || self.cancel.load(Ordering::SeqCst)
            || self.timed_out.load(Ordering::SeqCst)
        {
            return Duration::ZERO;
        }
        let mut deadline = self.deadline.lock().expect("dialog deadline lock");
        if Instant::now() >= *deadline {
            self.timed_out.store(true, Ordering::SeqCst);
            return Duration::ZERO;
        }
        let next = (*deadline + extra).min(self.max_deadline);
        let added = next.saturating_duration_since(*deadline);
        if added.is_zero() {
            return Duration::ZERO;
        }
        *deadline = next;
        let add_ms = u64::try_from(added.as_millis()).unwrap_or(0);
        let _ = self
            .limit_ms
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |current| {
                Some(current.saturating_add(add_ms).min(self.max_limit_ms))
            });
        added
    }

    #[must_use]
    pub fn can_extend_timeout(&self) -> bool {
        if self.cancel.load(Ordering::SeqCst) || self.timed_out.load(Ordering::SeqCst) {
            return false;
        }
        let deadline = *self.deadline.lock().expect("dialog deadline lock");
        Instant::now() < deadline && deadline < self.max_deadline
    }

    #[must_use]
    pub fn remaining_us(&self) -> u64 {
        let deadline = *self.deadline.lock().expect("dialog deadline lock");
        u64::try_from(
            deadline
                .saturating_duration_since(Instant::now())
                .as_micros(),
        )
        .unwrap_or(u64::MAX)
    }

    pub fn should_close(&self, milliseconds: usize) -> bool {
        if self.cancel.load(Ordering::SeqCst) {
            return true;
        }
        let elapsed_ms = u64::try_from(milliseconds).unwrap_or(u64::MAX);
        if elapsed_ms >= self.limit_ms.load(Ordering::SeqCst)
            || Instant::now() >= *self.deadline.lock().expect("dialog deadline lock")
        {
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
            !self.timed_out.load(Ordering::SeqCst)
                && Instant::now() < *self.deadline.lock().expect("dialog deadline lock"),
            FailureKind::ApprovalTimedOut
        );
        Ok(approved)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::broker::preferences::APPROVAL_DIALOG_EXTENSION_STEP_SECONDS;
    use crate::broker::work_state::WorkState;
    use std::cell::Cell;
    fn timer_state(deadline: Instant) -> ApprovalDialogState {
        let max_extra = Duration::from_secs(
            APPROVAL_DIALOG_MAX_TIMEOUT_SECONDS - APPROVAL_DIALOG_TIMEOUT_SECONDS,
        );
        ApprovalDialogState {
            work: None,
            dialog: Mutex::new(None),
            cancel: Arc::new(AtomicBool::new(false)),
            timed_out: AtomicBool::new(false),
            deadline: Mutex::new(deadline),
            max_deadline: deadline + max_extra,
            limit_ms: AtomicU64::new(TOTAL_TIMEOUT_MS),
            max_limit_ms: MAX_TOTAL_TIMEOUT_MS,
        }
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
