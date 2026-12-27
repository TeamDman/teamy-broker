use crate::broker::app_request::AppRequest;
use crate::cli::completion_policy::CompletionPolicy;
use crate::protocol::pairing_comparison::PairingCode;
use arbitrary::Arbitrary;
use facet::Facet;
use std::time::Duration;
use teamy_cancellation::CancellationToken;

#[derive(Facet, Arbitrary, Debug, PartialEq)]
#[repr(u8)]
pub enum PhoneCommand {
    /// Launch the interactive inline setup, pairing, and hardware co-signer wizard.
    Wizard(super::wizard::PhoneWizardArgs),
    /// Show redacted phone relationship, pairing window, listener and connection status.
    Status(super::status::PhoneStatusArgs),
    /// List the one exact no-vault phone relationship without keys or certificates.
    List(super::list::PhoneListArgs),
    /// Save runtime phone settings while the broker is stopped; revoke before changing an enrolled profile.
    Configure(super::configure::PhoneConfigureArgs),
    /// Inspect or validate the local phone profile without connecting or changing trust.
    Config(super::config::PhoneConfigArgs),
    /// Arm one five-minute phone no-vault enrollment attempt; includes the copyable connection string when configured.
    Pair(super::pair::PhonePairArgs),
    /// Inspect the active ephemeral pairing comparison for an exact attempt UUID.
    Inspect(super::inspect::PhoneInspectArgs),
    /// Confirm an active pairing comparison by reading the phone-displayed code from stdin.
    Confirm(super::confirm::PhoneConfirmArgs),
    /// Cancel an active pairing comparison attempt without revoking stored trust.
    Cancel(super::cancel::PhoneCancelArgs),
    /// Revoke the enrolled phone identity, close its connection/listener, and cancel any pairing window.
    Revoke(super::revoke::PhoneRevokeArgs),
    /// Authorize one exact phone credential action; supply requires explicit --supply.
    Authorize(super::authorize::PhoneAuthorizeArgs),
    /// Export the paired phone's hardware ECDSA P-256 update co-signer key or co-sign a manifest.
    Cosigner(super::cosigner::PhoneCosignerArgs),
}

impl PhoneCommand {
    #[must_use]
    pub const fn completion_policy(&self) -> CompletionPolicy {
        match self {
            Self::Configure(_)
            | Self::Pair(_)
            | Self::Confirm(_)
            | Self::Cancel(_)
            | Self::Revoke(_)
            | Self::Authorize(_) => CompletionPolicy::ReportConfirmedMutation,
            Self::Wizard(_)
            | Self::Status(_)
            | Self::List(_)
            | Self::Config(_)
            | Self::Inspect(_)
            | Self::Cosigner(_) => CompletionPolicy::CancellationWins,
        }
    }

    #[must_use]
    pub const fn elapsed_duration_warn_threshold(&self) -> Option<Duration> {
        match self {
            Self::Configure(_) | Self::Config(_) => Some(Duration::from_secs(10)),
            Self::Wizard(_)
            | Self::Status(_)
            | Self::List(_)
            | Self::Pair(_)
            | Self::Inspect(_)
            | Self::Confirm(_)
            | Self::Cancel(_)
            | Self::Revoke(_)
            | Self::Authorize(_)
            | Self::Cosigner(_) => None,
        }
    }

    #[must_use]
    pub const fn prefers_json(&self) -> bool {
        match self {
            Self::Config(args) => args.prefers_json(),
            Self::Cosigner(args) => args.prefers_json(),
            _ => false,
        }
    }

    #[must_use]
    pub const fn supports_csv(&self) -> bool {
        matches!(self, Self::Inspect(_) | Self::Confirm(_) | Self::Cancel(_))
    }

    #[must_use]
    pub const fn name(&self) -> &'static str {
        match self {
            Self::Wizard(_) => "phone-wizard",
            Self::Status(_) => "phone-status",
            Self::List(_) => "phone-list",
            Self::Configure(_) => "phone-configure",
            Self::Config(args) => args.name(),
            Self::Pair(_) => "phone-pair",
            Self::Inspect(_) => "phone-inspect",
            Self::Confirm(_) => "phone-confirm",
            Self::Cancel(_) => "phone-cancel",
            Self::Revoke(_) => "phone-revoke",
            Self::Authorize(_) => "phone-authorize",
            Self::Cosigner(args) => args.name(),
        }
    }

    pub(crate) fn read_comparison(
        &self,
        cancellation: &CancellationToken,
    ) -> eyre::Result<Option<PairingCode>> {
        match self {
            Self::Confirm(args) => args.read_comparison(cancellation).map(Some),
            _ => Ok(None),
        }
    }

    /// # Errors
    /// Rejects invalid configuration, attempt IDs, paths, or missing stdin comparison.
    pub fn into_request_with_comparison(
        self,
        comparison: Option<PairingCode>,
    ) -> eyre::Result<AppRequest> {
        Ok(match self {
            Self::Wizard(args) => AppRequest::PhoneWizard(args.into_request()?),
            Self::Status(_) => AppRequest::PhoneStatus,
            Self::List(_) => AppRequest::PhoneList,
            Self::Configure(args) => AppRequest::PhoneConfig(args.into_request()?),
            Self::Config(args) => AppRequest::PhoneConfig(args.into_request()?),
            Self::Pair(_) => AppRequest::PhonePair,
            Self::Inspect(args) => args.into_request()?,
            Self::Confirm(args) => args.into_request(comparison)?,
            Self::Cancel(args) => args.into_request()?,
            Self::Revoke(_) => AppRequest::PhoneRevoke,
            Self::Authorize(args) => AppRequest::PhoneAuthorize(args.into_request()?),
            Self::Cosigner(args) => args.into_request()?,
        })
    }
}
