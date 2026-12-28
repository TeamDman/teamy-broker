use super::user_preferences::UserPreferences;
use facet::Facet;

#[derive(Debug, Facet)]
pub(super) struct UserPreferencesV1 {
    pub schema_version: u32,
    pub approve_cooldown_seconds: u64,
    pub deny_cooldown_seconds: u64,
    pub max_grant_duration_seconds: u64,
    pub max_app_signing_grant_duration_seconds: u64,
    pub max_service_update_grant_duration_seconds: u64,
    pub suppress_desktop_dialog_in_fullscreen: bool,
    pub auto_route_to_connected_phone: bool,
}

impl UserPreferencesV1 {
    pub const SCHEMA_VERSION: u32 = 1;
}

impl From<&UserPreferences> for UserPreferencesV1 {
    fn from(preferences: &UserPreferences) -> Self {
        Self {
            schema_version: Self::SCHEMA_VERSION,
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
        }
    }
}
