use crate::broker::preferences::PreferencesAction;
use crate::broker::preferences::PreferencesRequest;
use arbitrary::Arbitrary;
use facet::Facet;
use figue as args;
use std::path::PathBuf;

#[derive(Facet, Arbitrary, Debug, PartialEq)]
#[facet(rename_all = "kebab-case")]
pub struct ConfigShowArgs {
    /// Explicit absolute configuration directory; defaults to the application home.
    #[facet(args::named)]
    pub app_home: Option<String>,
}

impl ConfigShowArgs {
    /// # Errors
    /// Rejects a relative application home.
    pub fn into_request(self) -> eyre::Result<PreferencesRequest> {
        PreferencesRequest::new(self.app_home.map(PathBuf::from), PreferencesAction::Show)
    }
}
