use super::phone_cosigner_command::PhoneCosignerCommand;
use crate::broker::app_request::AppRequest;
use arbitrary::Arbitrary;
use facet::Facet;
use figue as args;

#[derive(Facet, Arbitrary, Debug, PartialEq)]
pub struct PhoneCosignerArgs {
    #[facet(args::subcommand)]
    pub command: PhoneCosignerCommand,
}

impl PhoneCosignerArgs {
    #[must_use]
    pub const fn prefers_json(&self) -> bool {
        self.command.prefers_json()
    }

    #[must_use]
    pub const fn name(&self) -> &'static str {
        self.command.name()
    }

    /// # Errors
    /// Rejects invalid manifest or cosignature output paths before contacting the broker.
    pub fn into_request(self) -> eyre::Result<AppRequest> {
        self.command.into_request()
    }
}
