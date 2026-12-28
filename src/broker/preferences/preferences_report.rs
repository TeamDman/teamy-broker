use super::MaxAppSigningGrantDurationSeconds;
use super::MaxGrantDurationSeconds;
use super::MaxServiceUpdateGrantDurationSeconds;
use super::PreferencesSource;
use super::approval_cooldown_seconds::ApprovalCooldownSeconds;
use super::user_preferences::USER_PREFERENCES_SCHEMA_VERSION;
use super::user_preferences::UserPreferences;
use facet::Facet;

/// Effective per-user approval preferences and whether they come from defaults or saved configuration.
#[derive(Debug, Facet, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "Flat JSON/CSV preference report exposing independent boolean configuration fields"
)]
pub struct PreferencesReport {
    pub schema_version: u32,
    pub source: PreferencesSource,
    pub changed: bool,
    pub approve_cooldown_seconds: u64,
    pub deny_cooldown_seconds: u64,
    pub max_grant_duration_seconds: u64,
    pub max_app_signing_grant_duration_seconds: u64,
    pub max_service_update_grant_duration_seconds: u64,
    pub suppress_desktop_dialog_in_fullscreen: bool,
    pub auto_route_to_connected_phone: bool,
    pub default_approve_cooldown_seconds: u64,
    pub default_deny_cooldown_seconds: u64,
    pub default_max_grant_duration_seconds: u64,
    pub default_max_app_signing_grant_duration_seconds: u64,
    pub default_max_service_update_grant_duration_seconds: u64,
    pub default_suppress_desktop_dialog_in_fullscreen: bool,
    pub default_auto_route_to_connected_phone: bool,
    pub applies_on_next_dialog: bool,
}

impl PreferencesReport {
    #[must_use]
    pub fn new(preferences: UserPreferences, from_file: bool, changed: bool) -> Self {
        Self {
            schema_version: USER_PREFERENCES_SCHEMA_VERSION,
            source: if from_file {
                PreferencesSource::File
            } else {
                PreferencesSource::Default
            },
            changed,
            approve_cooldown_seconds: preferences.approval_cooldowns.approve_seconds(),
            deny_cooldown_seconds: preferences.approval_cooldowns.deny_seconds(),
            max_grant_duration_seconds: preferences.max_grant_duration.as_u64(),
            max_app_signing_grant_duration_seconds: preferences
                .max_app_signing_grant_duration
                .as_u64(),
            max_service_update_grant_duration_seconds: preferences
                .max_service_update_grant_duration
                .as_u64(),
            suppress_desktop_dialog_in_fullscreen: preferences
                .suppress_desktop_dialog_in_fullscreen,
            auto_route_to_connected_phone: preferences.auto_route_to_connected_phone,
            default_approve_cooldown_seconds: ApprovalCooldownSeconds::DEFAULT_APPROVE_SECONDS,
            default_deny_cooldown_seconds: ApprovalCooldownSeconds::DEFAULT_DENY_SECONDS,
            default_max_grant_duration_seconds: MaxGrantDurationSeconds::DEFAULT_SECONDS,
            default_max_app_signing_grant_duration_seconds:
                MaxAppSigningGrantDurationSeconds::DEFAULT_SECONDS,
            default_max_service_update_grant_duration_seconds:
                MaxServiceUpdateGrantDurationSeconds::DEFAULT_SECONDS,
            default_suppress_desktop_dialog_in_fullscreen:
                UserPreferences::DEFAULT_SUPPRESS_DESKTOP_DIALOG_IN_FULLSCREEN,
            default_auto_route_to_connected_phone:
                UserPreferences::DEFAULT_AUTO_ROUTE_TO_CONNECTED_PHONE,
            applies_on_next_dialog: true,
        }
    }
}
