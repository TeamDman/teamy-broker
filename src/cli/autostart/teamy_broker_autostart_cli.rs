use crate::broker::app_request::AppRequest;
use crate::broker::app_request::AutostartAction;
use arbitrary::Arbitrary;
use facet::Facet;
use figue::{self as args};

#[derive(Facet, Arbitrary, Debug, PartialEq)]
#[facet(rename_all = "kebab-case")]
pub struct AutostartArgs {
    /// Register teamy-broker to start automatically at Windows sign-in.
    #[facet(args::named, default)]
    pub enable: bool,
    /// Remove teamy-broker from Windows sign-in auto-start.
    #[facet(args::named, default)]
    pub disable: bool,
}

impl AutostartArgs {
    /// # Errors
    /// Rejects conflicting `--enable` and `--disable` flags.
    pub fn into_request(self) -> eyre::Result<AppRequest> {
        let action = match (self.enable, self.disable) {
            (true, false) => AutostartAction::Enable,
            (false, true) => AutostartAction::Disable,
            (false, false) => AutostartAction::Status,
            (true, true) => {
                return Err(eyre::eyre!("select at most one of --enable or --disable"));
            }
        };
        Ok(AppRequest::Autostart(action))
    }
}
