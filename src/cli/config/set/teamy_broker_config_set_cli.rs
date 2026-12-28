use super::AutoRoutePhoneArg;
use super::SuppressFullscreenArg;
use crate::broker::preferences::ApprovalCooldownSeconds;
use crate::broker::preferences::MaxAppSigningGrantDurationSeconds;
use crate::broker::preferences::MaxGrantDurationSeconds;
use crate::broker::preferences::MaxServiceUpdateGrantDurationSeconds;
use crate::broker::preferences::PreferencesAction;
use crate::broker::preferences::PreferencesRequest;
use arbitrary::Arbitrary;
use facet::Facet;
use figue as args;
use std::path::PathBuf;

#[derive(Facet, Arbitrary, Debug, PartialEq)]
#[facet(rename_all = "kebab-case")]
pub struct ConfigSetArgs {
    /// Cooldown in whole seconds (0-59) before the approve and manual-supply buttons become active (default: 3).
    #[facet(args::named, args::alias = "approve-cooldown-secs")]
    pub approve_cooldown_seconds: Option<u64>,
    /// Cooldown in whole seconds (0-59) before the deny button becomes active (default: 1).
    #[facet(args::named, args::alias = "deny-cooldown-secs")]
    pub deny_cooldown_seconds: Option<u64>,
    /// Maximum remembered consent duration in whole seconds (0-604800; 0 disables remembering, default: 604800 / 7 days).
    #[facet(args::named, args::alias = "max-grant-duration-secs")]
    pub max_grant_duration_seconds: Option<u64>,
    /// Maximum remembered grant duration for Tier 2 app & script signing in whole seconds (0-14400; default: 14400 / 4 hours).
    #[facet(args::named, args::alias = "max-app-signing-grant-duration-secs")]
    pub max_app_signing_grant_duration_seconds: Option<u64>,
    /// Maximum remembered grant duration for Tier 1 privileged service updates in whole seconds (0-1800; default: 1800 / 30 minutes).
    #[facet(args::named, args::alias = "max-service-update-grant-duration-secs")]
    pub max_service_update_grant_duration_seconds: Option<u64>,
    /// Suppress desktop approval dialogs while a fullscreen game or presentation is active (`true` or `false`; default: `true`).
    #[facet(args::named, args::alias = "suppress-desktop-dialog-in-fullscreen")]
    pub suppress_fullscreen: Option<SuppressFullscreenArg>,
    /// Automatically route `acquire`, `sign`, and `sign-apk` requests to an online paired phone (`true` or `false`; default: `true`).
    #[facet(args::named, args::alias = "auto-route-to-connected-phone")]
    pub auto_route_phone: Option<AutoRoutePhoneArg>,
    /// Explicit absolute configuration directory; defaults to the application home.
    #[facet(args::named)]
    pub app_home: Option<String>,
}

impl ConfigSetArgs {
    /// # Errors
    /// Rejects out-of-range cooldowns, relative homes, or requests with no settings specified.
    pub fn into_request(self) -> eyre::Result<PreferencesRequest> {
        let approve_cooldown_seconds = self
            .approve_cooldown_seconds
            .map(ApprovalCooldownSeconds::try_from)
            .transpose()?;
        let deny_cooldown_seconds = self
            .deny_cooldown_seconds
            .map(ApprovalCooldownSeconds::try_from)
            .transpose()?;
        let max_grant_duration_seconds = self
            .max_grant_duration_seconds
            .map(MaxGrantDurationSeconds::try_from)
            .transpose()?;
        let max_app_signing_grant_duration_seconds = self
            .max_app_signing_grant_duration_seconds
            .map(MaxAppSigningGrantDurationSeconds::try_from)
            .transpose()?;
        let max_service_update_grant_duration_seconds = self
            .max_service_update_grant_duration_seconds
            .map(MaxServiceUpdateGrantDurationSeconds::try_from)
            .transpose()?;
        PreferencesRequest::new(
            self.app_home.map(PathBuf::from),
            PreferencesAction::Set {
                approve_cooldown_seconds,
                deny_cooldown_seconds,
                max_grant_duration_seconds,
                max_app_signing_grant_duration_seconds,
                max_service_update_grant_duration_seconds,
                suppress_desktop_dialog_in_fullscreen: self
                    .suppress_fullscreen
                    .map(SuppressFullscreenArg::as_bool),
                auto_route_to_connected_phone: self
                    .auto_route_phone
                    .map(AutoRoutePhoneArg::as_bool),
            },
        )
    }
}
