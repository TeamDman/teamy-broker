use super::config_command::ConfigCommand;
use crate::broker::preferences::PreferencesRequest;
use crate::cli::completion_policy::CompletionPolicy;
use arbitrary::Arbitrary;
use facet::Facet;
use figue as args;

#[derive(Facet, Arbitrary, Debug, PartialEq)]
pub struct ConfigArgs {
    #[facet(args::subcommand)]
    pub command: ConfigCommand,
}

impl ConfigArgs {
    #[must_use]
    pub const fn completion_policy(&self) -> CompletionPolicy {
        self.command.completion_policy()
    }

    #[must_use]
    pub const fn name(&self) -> &'static str {
        self.command.name()
    }

    /// # Errors
    /// Rejects invalid preferences arguments before touching configuration files.
    pub fn into_request(self) -> eyre::Result<PreferencesRequest> {
        self.command.into_request()
    }
}
