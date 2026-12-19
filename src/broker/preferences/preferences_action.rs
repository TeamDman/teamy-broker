use super::approval_cooldown_seconds::ApprovalCooldownSeconds;

/// Typed preference configuration operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreferencesAction {
    Show,
    Set {
        approve_cooldown_seconds: Option<ApprovalCooldownSeconds>,
        deny_cooldown_seconds: Option<ApprovalCooldownSeconds>,
    },
    Reset {
        approve_cooldown: bool,
        deny_cooldown: bool,
    },
    Validate,
}
