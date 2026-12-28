use super::MaxAppSigningGrantDurationSeconds;
use super::MaxGrantDurationSeconds;
use super::MaxServiceUpdateGrantDurationSeconds;
use super::PreferencesResetScope;
use super::approval_cooldown_seconds::ApprovalCooldownSeconds;
use super::preferences_action::PreferencesAction;
use super::preferences_error::PreferencesError;
use super::preferences_report::PreferencesReport;
use super::user_preferences::UserPreferences;
use crate::paths::AppHome;
use std::io;
use std::path::PathBuf;

/// Validated preference operation inputs. Application home is resolved only when invoked.
#[derive(Debug, PartialEq)]
pub struct PreferencesRequest {
    home: Option<AppHome>,
    action: PreferencesAction,
}

impl PreferencesRequest {
    /// Validate preference arguments without performing filesystem I/O.
    ///
    /// # Errors
    /// Rejects a relative explicit home or a `set` request with no fields specified.
    pub fn new(home: Option<PathBuf>, action: PreferencesAction) -> eyre::Result<Self> {
        eyre::ensure!(
            home.as_ref().is_none_or(|path| path.is_absolute()),
            PreferencesError::RelativeHome
        );
        if let PreferencesAction::Set {
            approve_cooldown_seconds,
            deny_cooldown_seconds,
            max_grant_duration_seconds,
            max_app_signing_grant_duration_seconds,
            max_service_update_grant_duration_seconds,
            suppress_desktop_dialog_in_fullscreen,
            auto_route_to_connected_phone,
        } = action
        {
            eyre::ensure!(
                approve_cooldown_seconds.is_some()
                    || deny_cooldown_seconds.is_some()
                    || max_grant_duration_seconds.is_some()
                    || max_app_signing_grant_duration_seconds.is_some()
                    || max_service_update_grant_duration_seconds.is_some()
                    || suppress_desktop_dialog_in_fullscreen.is_some()
                    || auto_route_to_connected_phone.is_some(),
                PreferencesError::NoSettingsSpecified
            );
        }
        Ok(Self {
            home: home.map(AppHome),
            action,
        })
    }

    /// Execute the preference operation against the resolved `AppHome`.
    ///
    /// # Errors
    /// Returns [`PreferencesError`] when existing preferences are invalid or cannot be published.
    pub fn invoke(self) -> eyre::Result<PreferencesReport> {
        let home = self.home.map_or_else(AppHome::resolve, Ok)?;
        match self.action {
            PreferencesAction::Show | PreferencesAction::Validate => {
                let loaded = Self::load(&home)?;
                Ok(PreferencesReport::new(
                    loaded.unwrap_or_default(),
                    loaded.is_some(),
                    false,
                ))
            }
            PreferencesAction::Set {
                approve_cooldown_seconds,
                deny_cooldown_seconds,
                max_grant_duration_seconds,
                max_app_signing_grant_duration_seconds,
                max_service_update_grant_duration_seconds,
                suppress_desktop_dialog_in_fullscreen,
                auto_route_to_connected_phone,
            } => Self::set(
                &home,
                approve_cooldown_seconds,
                deny_cooldown_seconds,
                max_grant_duration_seconds,
                max_app_signing_grant_duration_seconds,
                max_service_update_grant_duration_seconds,
                suppress_desktop_dialog_in_fullscreen,
                auto_route_to_connected_phone,
            ),
            PreferencesAction::Reset(scope) => Self::reset(&home, scope),
        }
    }

    fn load(home: &AppHome) -> eyre::Result<Option<UserPreferences>> {
        UserPreferences::load_optional(home).map_err(|error| {
            let kind = error.downcast_ref::<io::Error>().map(io::Error::kind);
            tracing::warn!(%error, ?kind, "Failed to load user preferences");
            match kind {
                Some(io::ErrorKind::PermissionDenied) => PreferencesError::AccessDenied,
                Some(_) => PreferencesError::ReadFailed,
                None => PreferencesError::InvalidPreferences,
            }
            .into()
        })
    }

    fn publication_error(error: &eyre::Report) -> PreferencesError {
        let kind = error.downcast_ref::<io::Error>().map(io::Error::kind);
        tracing::warn!(%error, ?kind, "Failed to publish user preferences");
        PreferencesError::PublicationFailed
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "Applies explicit validated preference updates directly without a parameter bag"
    )]
    fn set(
        home: &AppHome,
        approve_cooldown_seconds: Option<ApprovalCooldownSeconds>,
        deny_cooldown_seconds: Option<ApprovalCooldownSeconds>,
        max_grant_duration_seconds: Option<MaxGrantDurationSeconds>,
        max_app_signing_grant_duration_seconds: Option<MaxAppSigningGrantDurationSeconds>,
        max_service_update_grant_duration_seconds: Option<MaxServiceUpdateGrantDurationSeconds>,
        suppress_desktop_dialog_in_fullscreen: Option<bool>,
        auto_route_to_connected_phone: Option<bool>,
    ) -> eyre::Result<PreferencesReport> {
        let mut next = Self::load(home)?.unwrap_or_default();
        if let Some(approve) = approve_cooldown_seconds {
            next.approval_cooldowns.approve = approve;
        }
        if let Some(deny) = deny_cooldown_seconds {
            next.approval_cooldowns.deny = deny;
        }
        if let Some(max_grant_duration) = max_grant_duration_seconds {
            next.max_grant_duration = max_grant_duration;
        }
        if let Some(max_app_signing) = max_app_signing_grant_duration_seconds {
            next.max_app_signing_grant_duration = max_app_signing;
        }
        if let Some(max_service_update) = max_service_update_grant_duration_seconds {
            next.max_service_update_grant_duration = max_service_update;
        }
        if let Some(suppress_fullscreen) = suppress_desktop_dialog_in_fullscreen {
            next.suppress_desktop_dialog_in_fullscreen = suppress_fullscreen;
        }
        if let Some(auto_route) = auto_route_to_connected_phone {
            next.auto_route_to_connected_phone = auto_route;
        }
        let changed = next
            .save(home)
            .map_err(|error| Self::publication_error(&error))?;
        Ok(PreferencesReport::new(next, true, changed))
    }

    fn reset(home: &AppHome, scope: PreferencesResetScope) -> eyre::Result<PreferencesReport> {
        if scope == PreferencesResetScope::All {
            let changed =
                UserPreferences::remove(home).map_err(|error| Self::publication_error(&error))?;
            return Ok(PreferencesReport::new(
                UserPreferences::default(),
                false,
                changed,
            ));
        }

        let Some(existing) = Self::load(home)? else {
            return Ok(PreferencesReport::new(
                UserPreferences::default(),
                false,
                false,
            ));
        };
        let mut next = existing;
        if scope.resets_approve() {
            next.approval_cooldowns.approve = ApprovalCooldownSeconds::default_approve();
        }
        if scope.resets_deny() {
            next.approval_cooldowns.deny = ApprovalCooldownSeconds::default_deny();
        }
        if scope.resets_max_grant_duration() {
            next.max_grant_duration = MaxGrantDurationSeconds::default();
        }
        if scope.resets_max_app_signing_grant_duration() {
            next.max_app_signing_grant_duration = MaxAppSigningGrantDurationSeconds::default();
        }
        if scope.resets_max_service_update_grant_duration() {
            next.max_service_update_grant_duration =
                MaxServiceUpdateGrantDurationSeconds::default();
        }
        if scope.resets_suppress_desktop_dialog_in_fullscreen() {
            next.suppress_desktop_dialog_in_fullscreen =
                UserPreferences::DEFAULT_SUPPRESS_DESKTOP_DIALOG_IN_FULLSCREEN;
        }
        if scope.resets_auto_route_to_connected_phone() {
            next.auto_route_to_connected_phone =
                UserPreferences::DEFAULT_AUTO_ROUTE_TO_CONNECTED_PHONE;
        }
        if next == UserPreferences::default() {
            let changed =
                UserPreferences::remove(home).map_err(|error| Self::publication_error(&error))?;
            Ok(PreferencesReport::new(next, false, changed))
        } else {
            let changed = next
                .save(home)
                .map_err(|error| Self::publication_error(&error))?;
            Ok(PreferencesReport::new(next, true, changed))
        }
    }
}

#[cfg(test)]
#[path = "preferences_request_tests.rs"]
mod tests;
