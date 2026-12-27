use super::signing_profile_command::SigningProfileCommand;
use crate::broker::signing_profile::SigningProfileRequest;
use crate::cli::completion_policy::CompletionPolicy;
use arbitrary::Arbitrary;
use facet::Facet;
use figue as args;

#[derive(Facet, Arbitrary, Debug, PartialEq)]
pub struct SigningProfileArgs {
    #[facet(args::subcommand)]
    pub command: SigningProfileCommand,
}

impl SigningProfileArgs {
    #[must_use]
    pub const fn completion_policy(&self) -> CompletionPolicy {
        self.command.completion_policy()
    }

    #[must_use]
    pub const fn name(&self) -> &'static str {
        self.command.name()
    }

    /// # Errors
    /// Rejects invalid non-secret profile fields or relative application homes before touching disk.
    pub fn into_request(self) -> eyre::Result<SigningProfileRequest> {
        self.command.into_request()
    }
}
