use super::MaxAppSigningGrantDurationSeconds;
use super::MaxGrantDurationSeconds;
use super::MaxServiceUpdateGrantDurationSeconds;
use super::PreferencesResetScope;
use super::approval_cooldown_seconds::ApprovalCooldownSeconds;

/// Typed preference configuration operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreferencesAction {
    Show,
    Set {
        approve_cooldown_seconds: Option<ApprovalCooldownSeconds>,
        deny_cooldown_seconds: Option<ApprovalCooldownSeconds>,
        max_grant_duration_seconds: Option<MaxGrantDurationSeconds>,
        max_app_signing_grant_duration_seconds: Option<MaxAppSigningGrantDurationSeconds>,
        max_service_update_grant_duration_seconds: Option<MaxServiceUpdateGrantDurationSeconds>,
        suppress_desktop_dialog_in_fullscreen: Option<bool>,
        auto_route_to_connected_phone: Option<bool>,
    },
    Reset(PreferencesResetScope),
    Validate,
}
