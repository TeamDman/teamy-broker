use super::grants_command::GrantsCommand;
use crate::broker::app_request::AppRequest;
use crate::cli::completion_policy::CompletionPolicy;
use arbitrary::Arbitrary;
use facet::Facet;
use figue as args;

#[derive(Facet, Arbitrary, Debug, PartialEq)]
pub struct GrantsArgs {
    #[facet(args::subcommand)]
    pub command: GrantsCommand,
}

impl GrantsArgs {
    #[must_use]
    pub const fn completion_policy(&self) -> CompletionPolicy {
        self.command.completion_policy()
    }

    #[must_use]
    pub const fn name(&self) -> &'static str {
        self.command.name()
    }

    /// # Errors
    /// Rejects invalid or conflicting grant arguments before IPC dispatch.
    pub fn into_request(self) -> eyre::Result<AppRequest> {
        self.command.into_request()
    }
}
