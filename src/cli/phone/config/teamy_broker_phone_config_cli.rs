use super::phone_config_command::PhoneConfigCommand;
use crate::broker::phone::config::phone_config_request::PhoneConfigRequest;
use arbitrary::Arbitrary;
use facet::Facet;
use figue as args;

#[derive(Facet, Arbitrary, Debug, PartialEq)]
pub struct PhoneConfigArgs {
    #[facet(args::subcommand)]
    pub command: PhoneConfigCommand,
}

impl PhoneConfigArgs {
    #[must_use]
    pub const fn prefers_json(&self) -> bool {
        self.command.prefers_json()
    }

    #[must_use]
    pub const fn name(&self) -> &'static str {
        self.command.name()
    }

    /// # Errors
    /// Rejects relative application homes before touching disk.
    pub fn into_request(self) -> eyre::Result<PhoneConfigRequest> {
        self.command.into_request()
    }
}
