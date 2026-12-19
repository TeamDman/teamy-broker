use super::PreferencesResetScope;
use super::approval_cooldown_seconds::ApprovalCooldownSeconds;

/// Typed preference configuration operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreferencesAction {
    Show,
    Set {
        approve_cooldown_seconds: Option<ApprovalCooldownSeconds>,
        deny_cooldown_seconds: Option<ApprovalCooldownSeconds>,
    },
    Reset(PreferencesResetScope),
    Validate,
}
