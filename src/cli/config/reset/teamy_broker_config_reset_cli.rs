use crate::broker::preferences::PreferencesAction;
use crate::broker::preferences::PreferencesRequest;
use arbitrary::Arbitrary;
use facet::Facet;
use figue as args;
use std::path::PathBuf;

#[derive(Facet, Arbitrary, Debug, PartialEq)]
#[facet(rename_all = "kebab-case")]
pub struct ConfigResetArgs {
    /// Reset only the approve button cooldown back to its built-in default (3 seconds).
    #[facet(args::named, default)]
    pub approve_cooldown: bool,
    /// Reset only the deny button cooldown back to its built-in default (1 second).
    #[facet(args::named, default)]
    pub deny_cooldown: bool,
    /// Explicit absolute configuration directory; defaults to the application home.
    #[facet(args::named)]
    pub app_home: Option<String>,
}

impl ConfigResetArgs {
    /// # Errors
    /// Rejects a relative application home.
    pub fn into_request(self) -> eyre::Result<PreferencesRequest> {
        PreferencesRequest::new(
            self.app_home.map(PathBuf::from),
            PreferencesAction::Reset {
                approve_cooldown: self.approve_cooldown,
                deny_cooldown: self.deny_cooldown,
            },
        )
    }
}
