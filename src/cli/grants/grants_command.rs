use crate::broker::app_request::AppRequest;
use crate::cli::completion_policy::CompletionPolicy;
use arbitrary::Arbitrary;
use facet::Facet;

#[derive(Facet, Arbitrary, Debug, PartialEq)]
#[repr(u8)]
pub enum GrantsCommand {
    /// List active remembered consent grants without exposing any secret values.
    List(super::list::GrantsListArgs),
    /// Show full non-secret metadata for a single remembered consent grant by UUID.
    Show(super::show::GrantsShowArgs),
    /// Revoke one remembered grant by UUID (--id) or revoke all remembered grants (--all).
    Revoke(super::revoke::GrantsRevokeArgs),
}

impl GrantsCommand {
    #[must_use]
    pub const fn completion_policy(&self) -> CompletionPolicy {
        match self {
            Self::List(_) | Self::Show(_) => CompletionPolicy::CancellationWins,
            Self::Revoke(_) => CompletionPolicy::ReportConfirmedMutation,
        }
    }

    #[must_use]
    pub const fn name(&self) -> &'static str {
        match self {
            Self::List(_) => "grants-list",
            Self::Show(_) => "grants-show",
            Self::Revoke(_) => "grants-revoke",
        }
    }

    /// # Errors
    /// Rejects invalid or conflicting grant arguments before IPC dispatch.
    pub fn into_request(self) -> eyre::Result<AppRequest> {
        match self {
            Self::List(args) => Ok(args.into_request()),
            Self::Show(args) => args.into_request(),
            Self::Revoke(args) => args.into_request(),
        }
    }
}
