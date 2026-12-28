use crate::broker::preferences::PreferencesAction;
use crate::broker::preferences::PreferencesRequest;
use crate::broker::preferences::PreferencesResetScope;
use arbitrary::Arbitrary;
use facet::Facet;
use figue as args;
use std::path::PathBuf;

#[derive(Facet, Arbitrary, Debug, PartialEq)]
#[facet(rename_all = "kebab-case")]
#[expect(
    clippy::struct_excessive_bools,
    reason = "Independent CLI reset selector flags parsed by Figue"
)]
pub struct ConfigResetArgs {
    /// Remove all saved preferences. Use alone.
    #[facet(args::named, default)]
    pub all: bool,
    /// Reset the approve button cooldown back to its built-in default (3 seconds).
    #[facet(args::named, default)]
    pub approve_cooldown: bool,
    /// Reset the deny button cooldown back to its built-in default (1 second).
    #[facet(args::named, default)]
    pub deny_cooldown: bool,
    /// Reset the maximum remembered grant duration back to its built-in default (7 days).
    #[facet(args::named, default)]
    pub max_grant_duration: bool,
    /// Reset the maximum Tier 2 app-code-signing grant duration back to its built-in default (4 hours).
    #[facet(args::named, default)]
    pub max_app_signing_grant_duration: bool,
    /// Reset the maximum Tier 1 privileged-service-update grant duration back to its built-in default (30 minutes).
    #[facet(args::named, default)]
    pub max_service_update_grant_duration: bool,
    /// Reset fullscreen desktop dialog suppression back to its built-in default (true).
    #[facet(
        args::named,
        default,
        args::alias = "suppress-desktop-dialog-in-fullscreen"
    )]
    pub suppress_fullscreen: bool,
    /// Reset automatic routing to a connected paired phone back to its built-in default (true).
    #[facet(args::named, default, args::alias = "auto-route-to-connected-phone")]
    pub auto_route_phone: bool,
    /// Explicit absolute configuration directory; defaults to the application home.
    #[facet(args::named)]
    pub app_home: Option<String>,
}

impl ConfigResetArgs {
    /// # Errors
    /// Rejects missing or conflicting targets and relative application homes.
    pub fn into_request(self) -> eyre::Result<PreferencesRequest> {
        PreferencesRequest::new(
            self.app_home.map(PathBuf::from),
            PreferencesAction::Reset(PreferencesResetScope::from_flags(
                self.all,
                self.approve_cooldown,
                self.deny_cooldown,
                self.max_grant_duration,
                self.max_app_signing_grant_duration,
                self.max_service_update_grant_duration,
                self.suppress_fullscreen,
                self.auto_route_phone,
            )?),
        )
    }
}
