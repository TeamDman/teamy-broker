use super::phone_command::PhoneCommand;
use crate::broker::app_request::AppRequest;
use crate::cli::completion_policy::CompletionPolicy;
use crate::protocol::pairing_comparison::PairingCode;
use arbitrary::Arbitrary;
use facet::Facet;
use figue as args;
use std::time::Duration;
use teamy_cancellation::CancellationToken;

#[derive(Facet, Arbitrary, Debug, PartialEq)]
pub struct PhoneArgs {
    #[facet(args::subcommand)]
    pub command: PhoneCommand,
}

impl PhoneArgs {
    #[must_use]
    pub const fn completion_policy(&self) -> CompletionPolicy {
        self.command.completion_policy()
    }

    #[must_use]
    pub const fn elapsed_duration_warn_threshold(&self) -> Option<Duration> {
        self.command.elapsed_duration_warn_threshold()
    }

    #[must_use]
    pub const fn prefers_json(&self) -> bool {
        self.command.prefers_json()
    }

    #[must_use]
    pub const fn supports_csv(&self) -> bool {
        self.command.supports_csv()
    }

    #[must_use]
    pub const fn name(&self) -> &'static str {
        self.command.name()
    }

    pub(crate) fn read_comparison(
        &self,
        cancellation: &CancellationToken,
    ) -> eyre::Result<Option<PairingCode>> {
        self.command.read_comparison(cancellation)
    }

    /// # Errors
    /// Rejects invalid configuration, attempt IDs, paths, or missing stdin comparison.
    pub fn into_request_with_comparison(
        self,
        comparison: Option<PairingCode>,
    ) -> eyre::Result<AppRequest> {
        self.command.into_request_with_comparison(comparison)
    }
}
