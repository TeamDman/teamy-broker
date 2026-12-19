use crate::broker::preferences::PreferencesRequest;
use crate::cli::completion_policy::CompletionPolicy;
use arbitrary::Arbitrary;
use facet::Facet;

#[derive(Facet, Arbitrary, Debug, PartialEq)]
#[repr(u8)]
pub enum ConfigCommand {
    /// Show effective approval preferences and whether they come from defaults or saved configuration.
    Show(super::show::ConfigShowArgs),
    /// Save approval dialog button cooldown preferences (0-59 seconds); changes apply on the next dialog.
    Set(super::set::ConfigSetArgs),
    /// Reset saved preferences back to built-in defaults (3s approve, 1s deny).
    Reset(super::reset::ConfigResetArgs),
    /// Validate saved preferences without starting the broker or changing settings.
    Validate(super::validate::ConfigValidateArgs),
}

impl ConfigCommand {
    #[must_use]
    pub const fn completion_policy(&self) -> CompletionPolicy {
        match self {
            Self::Set(_) | Self::Reset(_) => CompletionPolicy::ReportConfirmedMutation,
            Self::Show(_) | Self::Validate(_) => CompletionPolicy::CancellationWins,
        }
    }

    #[must_use]
    pub const fn name(&self) -> &'static str {
        match self {
            Self::Show(_) => "config-show",
            Self::Set(_) => "config-set",
            Self::Reset(_) => "config-reset",
            Self::Validate(_) => "config-validate",
        }
    }

    /// # Errors
    /// Rejects invalid preferences arguments before touching configuration files.
    pub fn into_request(self) -> eyre::Result<PreferencesRequest> {
        match self {
            Self::Show(args) => args.into_request(),
            Self::Set(args) => args.into_request(),
            Self::Reset(args) => args.into_request(),
            Self::Validate(args) => args.into_request(),
        }
    }
}
