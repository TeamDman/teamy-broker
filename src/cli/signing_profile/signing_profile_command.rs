use crate::broker::signing_profile::SigningProfileRequest;
use crate::cli::completion_policy::CompletionPolicy;
use arbitrary::Arbitrary;
use facet::Facet;

#[derive(Facet, Arbitrary, Debug, PartialEq)]
#[repr(u8)]
#[expect(
    clippy::large_enum_variant,
    reason = "Figue CLI subcommand schema owns parsed argument structs directly"
)]
pub enum SigningProfileCommand {
    /// Show the saved non-secret signing profile references and thumbprints.
    Show(super::show::SigningProfileShowArgs),
    /// Save non-secret 1Password signing item references, public thumbprints, and optional signtool/timestamp settings.
    Set(super::set::SigningProfileSetArgs),
    /// Remove `signing-profile.json` from the application home.
    Clear(super::clear::SigningProfileClearArgs),
}

impl SigningProfileCommand {
    #[must_use]
    pub const fn completion_policy(&self) -> CompletionPolicy {
        match self {
            Self::Show(_) => CompletionPolicy::CancellationWins,
            Self::Set(_) | Self::Clear(_) => CompletionPolicy::ReportConfirmedMutation,
        }
    }

    #[must_use]
    pub const fn name(&self) -> &'static str {
        match self {
            Self::Show(_) => "signing-profile-show",
            Self::Set(_) => "signing-profile-set",
            Self::Clear(_) => "signing-profile-clear",
        }
    }

    /// # Errors
    /// Rejects invalid non-secret profile fields or relative application homes before touching disk.
    pub fn into_request(self) -> eyre::Result<SigningProfileRequest> {
        match self {
            Self::Show(args) => args.into_request(),
            Self::Set(args) => args.into_request(),
            Self::Clear(args) => args.into_request(),
        }
    }
}
