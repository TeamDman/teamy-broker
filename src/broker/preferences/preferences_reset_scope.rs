use super::PreferencesError;

/// Explicit selection of preferences to restore to defaults.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreferencesResetScope {
    All,
    Approve,
    Deny,
    MaxGrantDuration,
    MaxAppSigningGrantDuration,
    MaxServiceUpdateGrantDuration,
    SuppressDesktopDialogInFullscreen,
    AutoRouteToConnectedPhone,
    Selected {
        approve: bool,
        deny: bool,
        max_grant_duration: bool,
        max_app_signing_grant_duration: bool,
        max_service_update_grant_duration: bool,
        suppress_desktop_dialog_in_fullscreen: bool,
        auto_route_to_connected_phone: bool,
    },
}

impl PreferencesResetScope {
    /// # Errors
    /// Requires either all preferences or at least one individual preference flag.
    #[expect(
        clippy::fn_params_excessive_bools,
        clippy::too_many_arguments,
        reason = "Maps independent CLI reset flags to one validated scope"
    )]
    pub fn from_flags(
        all: bool,
        approve: bool,
        deny: bool,
        max_grant_duration: bool,
        max_app_signing_grant_duration: bool,
        max_service_update_grant_duration: bool,
        suppress_desktop_dialog_in_fullscreen: bool,
        auto_route_to_connected_phone: bool,
    ) -> Result<Self, PreferencesError> {
        match (
            all,
            approve,
            deny,
            max_grant_duration,
            max_app_signing_grant_duration,
            max_service_update_grant_duration,
            suppress_desktop_dialog_in_fullscreen,
            auto_route_to_connected_phone,
        ) {
            (true, false, false, false, false, false, false, false)
            | (false, true, true, true, true, true, true, true) => Ok(Self::All),
            (false, true, false, false, false, false, false, false) => Ok(Self::Approve),
            (false, false, true, false, false, false, false, false) => Ok(Self::Deny),
            (false, false, false, true, false, false, false, false) => Ok(Self::MaxGrantDuration),
            (false, false, false, false, true, false, false, false) => {
                Ok(Self::MaxAppSigningGrantDuration)
            }
            (false, false, false, false, false, true, false, false) => {
                Ok(Self::MaxServiceUpdateGrantDuration)
            }
            (false, false, false, false, false, false, true, false) => {
                Ok(Self::SuppressDesktopDialogInFullscreen)
            }
            (false, false, false, false, false, false, false, true) => {
                Ok(Self::AutoRouteToConnectedPhone)
            }
            (false, false, false, false, false, false, false, false) => {
                Err(PreferencesError::NoResetTargetSpecified)
            }
            (
                false,
                approve,
                deny,
                max_grant_duration,
                max_app_signing_grant_duration,
                max_service_update_grant_duration,
                suppress_desktop_dialog_in_fullscreen,
                auto_route_to_connected_phone,
            ) => Ok(Self::Selected {
                approve,
                deny,
                max_grant_duration,
                max_app_signing_grant_duration,
                max_service_update_grant_duration,
                suppress_desktop_dialog_in_fullscreen,
                auto_route_to_connected_phone,
            }),
            (true, ..) => Err(PreferencesError::ConflictingResetTargets),
        }
    }

    #[must_use]
    pub const fn resets_approve(self) -> bool {
        matches!(
            self,
            Self::All | Self::Approve | Self::Selected { approve: true, .. }
        )
    }

    #[must_use]
    pub const fn resets_deny(self) -> bool {
        matches!(
            self,
            Self::All | Self::Deny | Self::Selected { deny: true, .. }
        )
    }

    #[must_use]
    pub const fn resets_max_grant_duration(self) -> bool {
        matches!(
            self,
            Self::All
                | Self::MaxGrantDuration
                | Self::Selected {
                    max_grant_duration: true,
                    ..
                }
        )
    }

    #[must_use]
    pub const fn resets_max_app_signing_grant_duration(self) -> bool {
        matches!(
            self,
            Self::All
                | Self::MaxAppSigningGrantDuration
                | Self::Selected {
                    max_app_signing_grant_duration: true,
                    ..
                }
        )
    }

    #[must_use]
    pub const fn resets_max_service_update_grant_duration(self) -> bool {
        matches!(
            self,
            Self::All
                | Self::MaxServiceUpdateGrantDuration
                | Self::Selected {
                    max_service_update_grant_duration: true,
                    ..
                }
        )
    }

    #[must_use]
    pub const fn resets_suppress_desktop_dialog_in_fullscreen(self) -> bool {
        matches!(
            self,
            Self::All
                | Self::SuppressDesktopDialogInFullscreen
                | Self::Selected {
                    suppress_desktop_dialog_in_fullscreen: true,
                    ..
                }
        )
    }

    #[must_use]
    pub const fn resets_auto_route_to_connected_phone(self) -> bool {
        matches!(
            self,
            Self::All
                | Self::AutoRouteToConnectedPhone
                | Self::Selected {
                    auto_route_to_connected_phone: true,
                    ..
                }
        )
    }
}
