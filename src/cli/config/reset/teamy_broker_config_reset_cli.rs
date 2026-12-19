use crate::broker::preferences::PreferencesAction;
use crate::broker::preferences::PreferencesRequest;
use crate::broker::preferences::PreferencesResetScope;
use arbitrary::Arbitrary;
use facet::Facet;
use figue as args;
use std::path::PathBuf;

#[derive(Facet, Arbitrary, Debug, PartialEq)]
#[facet(rename_all = "kebab-case")]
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
            )?),
        )
    }
}
