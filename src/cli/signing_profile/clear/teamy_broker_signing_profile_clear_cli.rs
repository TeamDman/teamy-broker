use crate::broker::signing_profile::SigningProfileAction;
use crate::broker::signing_profile::SigningProfileRequest;
use arbitrary::Arbitrary;
use facet::Facet;
use figue as args;
use std::path::PathBuf;

#[derive(Facet, Arbitrary, Debug, PartialEq)]
#[facet(rename_all = "kebab-case")]
pub struct SigningProfileClearArgs {
    /// Explicit absolute configuration directory; defaults to the application home.
    #[facet(args::named)]
    pub app_home: Option<String>,
}

impl SigningProfileClearArgs {
    /// # Errors
    /// Rejects relative explicit application homes.
    pub fn into_request(self) -> eyre::Result<SigningProfileRequest> {
        SigningProfileRequest::new(
            self.app_home.map(PathBuf::from),
            SigningProfileAction::Clear,
        )
    }
}
