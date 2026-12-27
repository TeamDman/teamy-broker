use super::completion_policy::CompletionPolicy;
use super::output::OutputFormat;
use crate::broker::app_request::AppRequest;
use crate::protocol::pairing_comparison::PairingCode;
use arbitrary::Arbitrary;
use facet::Facet;
use std::time::Duration;
#[derive(Facet, Arbitrary, Debug, PartialEq)]
#[repr(u8)]
pub enum Command {
    /// Perform interactive first-time setup for the current Windows user and verify 1Password CLI availability.
    Setup(super::setup::SetupArgs),
    /// Start the per-user broker detached in the background with a Windows system tray icon.
    Start(super::start::StartArgs),
    /// Run the per-user daemon (with system tray by default); requires first-time setup and the interactive desktop.
    Serve(super::serve::ServeArgs),
    /// Enable, disable, or inspect automatic startup at Windows sign-in for the current user.
    Autostart(super::autostart::AutostartArgs),
    /// Show, update, validate, or reset per-user broker preferences (such as approval button cooldowns and max remembered grant duration).
    Config(super::config::ConfigArgs),
    /// List or revoke remembered consent grants.
    Grants(super::grants::GrantsArgs),
    /// Show, set, or clear non-secret code-signing references in `signing-profile.json`.
    SigningProfile(super::signing_profile::SigningProfileArgs),
    /// Authenticode-sign a local artifact inside the broker without exposing raw private keys over IPC.
    Sign(super::sign::SignArgs),
    /// Save runtime phone settings while the broker is stopped; revoke before changing an enrolled profile.
    PhoneConfigure(super::phone_configure::PhoneConfigureArgs),
    /// Show local profile readiness; private values require --show-values.
    PhoneConfigShow(super::phone_config_show::PhoneConfigShowArgs),
    /// Validate the local profile and Java executable without connecting or changing trust.
    PhoneConfigValidate(super::phone_config_validate::PhoneConfigValidateArgs),
    /// Arm one five-minute phone no-vault enrollment attempt; compare both screens or use exact-ID CLI confirmation.
    PhonePair(super::phone_pair::PhonePairArgs),
    /// Scoped ephemeral pairing comparison control; never expands credential permissions.
    PhonePairCancel(super::phone_pair_cancel::PhonePairCancelArgs),
    /// Scoped ephemeral pairing comparison control; never expands credential permissions.
    PhonePairConfirm(super::phone_pair_confirm::PhonePairConfirmArgs),
    /// Scoped ephemeral pairing comparison control; never expands credential permissions.
    PhonePairInspect(super::phone_pair_inspect::PhonePairInspectArgs),
    /// Revoke the enrolled phone identity, close its connection/listener, and cancel any pairing window.
    PhoneRevoke(super::phone_revoke::PhoneRevokeArgs),
    /// List the one exact no-vault phone relationship without keys or certificates.
    PhoneList(super::phone_list::PhoneListArgs),
    /// Show redacted phone relationship, pairing window, listener and connection status.
    PhoneStatus(super::phone_status::PhoneStatusArgs),
    /// Export the paired phone's hardware ECDSA P-256 update co-signer public key (SPKI) and SHA-256 fingerprint.
    PhoneCosignerExport(super::phone_cosigner_export::PhoneCosignerExportArgs),
    /// Request a verified Phase 4 phone hardware ECDSA P-256 co-signature over a `SignedUpdateManifest` JSON file.
    PhoneCosignManifest(super::phone_cosign_manifest::PhoneCosignManifestArgs),
    /// Authorize one exact phone credential action; supply requires explicit --supply.
    PhoneAuthorize(super::phone_authorize::PhoneAuthorizeArgs),
    /// Show redacted daemon and lease counts. Does not autostart.
    Status(super::status::StatusArgs),
    /// Propose a harmless resident attention check; opening it requires --show-test-dialog.
    Preview(super::preview::PreviewArgs),
    /// Purge one opaque lease ID or all broker-owned leases.
    Purge(super::purge::PurgeArgs),
    /// Stop only when no work or cached leases remain; --force authorizes maintenance interruption.
    Stop(super::stop::StopArgs),
    /// Internal scheduled cleanup: opaque lease ID only.
    Cleanup(super::cleanup::CleanupArgs),
}
impl Command {
    #[must_use]
    pub const fn completion_policy(&self) -> CompletionPolicy {
        match self {
            Self::Setup(_)
            | Self::Start(_)
            | Self::Autostart(_)
            | Self::PhoneConfigure(_)
            | Self::PhonePair(_)
            | Self::PhoneRevoke(_)
            | Self::PhoneAuthorize(_)
            | Self::PhonePairCancel(_)
            | Self::PhonePairConfirm(_)
            | Self::Stop(_)
            | Self::Purge(_)
            | Self::Cleanup(_)
            | Self::Sign(_) => CompletionPolicy::ReportConfirmedMutation,
            Self::Serve(_)
            | Self::PhoneConfigShow(_)
            | Self::PhoneConfigValidate(_)
            | Self::PhoneList(_)
            | Self::PhoneStatus(_)
            | Self::PhoneCosignerExport(_)
            | Self::PhoneCosignManifest(_)
            | Self::PhonePairInspect(_)
            | Self::Status(_)
            | Self::Preview(_) => CompletionPolicy::CancellationWins,
            Self::Config(args) => args.completion_policy(),
            Self::Grants(args) => args.completion_policy(),
            Self::SigningProfile(args) => args.completion_policy(),
        }
    }

    #[must_use]
    pub const fn elapsed_duration_warn_threshold(&self) -> Option<Duration> {
        match self {
            Self::Setup(_) => Some(Duration::from_secs(30)),
            Self::Start(_)
            | Self::Autostart(_)
            | Self::Config(_)
            | Self::Grants(_)
            | Self::SigningProfile(_)
            | Self::PhoneConfigure(_)
            | Self::PhoneConfigShow(_)
            | Self::PhoneConfigValidate(_)
            | Self::Status(_)
            | Self::Stop(_)
            | Self::Purge(_)
            | Self::Cleanup(_) => Some(Duration::from_secs(10)),
            Self::Preview(args) if !args.show_test_dialog => Some(Duration::from_secs(10)),
            Self::Serve(_)
            | Self::PhonePair(_)
            | Self::PhoneRevoke(_)
            | Self::PhoneAuthorize(_)
            | Self::PhonePairCancel(_)
            | Self::PhonePairConfirm(_)
            | Self::PhoneList(_)
            | Self::PhoneStatus(_)
            | Self::PhoneCosignerExport(_)
            | Self::PhoneCosignManifest(_)
            | Self::PhonePairInspect(_)
            | Self::Preview(_)
            | Self::Sign(_) => None,
        }
    }

    /// # Errors
    /// Rejects output formats that cannot represent this command's result before execution.
    pub fn validate_output_format(&self, requested: Option<OutputFormat>) -> eyre::Result<()> {
        super::output_policy::validate(self, requested)
    }

    /// Resolve effective output format combining global `--output-format` and subcommand `--json`.
    ///
    /// # Errors
    /// Rejects conflicting `--json` + `--output-format` combinations or unsupported CSV output.
    pub fn effective_output_format(
        &self,
        requested: Option<OutputFormat>,
    ) -> eyre::Result<Option<OutputFormat>> {
        let json_flag = matches!(self, Self::PhoneCosignerExport(args) if args.json)
            || matches!(self, Self::PhoneCosignManifest(args) if args.json);
        let effective = if json_flag {
            match requested {
                None | Some(OutputFormat::Json) => Some(OutputFormat::Json),
                Some(OutputFormat::Text | OutputFormat::Csv) => {
                    eyre::bail!("--json conflicts with --output-format");
                }
            }
        } else {
            requested
        };
        self.validate_output_format(effective)?;
        Ok(effective)
    }

    #[must_use]
    pub const fn name(&self) -> &'static str {
        match self {
            Self::Setup(_) => "setup",
            Self::Start(_) => "start",
            Self::Serve(_) => "serve",
            Self::Autostart(_) => "autostart",
            Self::Config(args) => args.name(),
            Self::Grants(args) => args.name(),
            Self::SigningProfile(args) => args.name(),
            Self::Sign(_) => "sign",
            Self::PhoneConfigure(_) => "phone-configure",
            Self::PhoneConfigShow(_) => "phone-config-show",
            Self::PhoneConfigValidate(_) => "phone-config-validate",
            Self::PhonePair(_) => "phone-pair",
            Self::PhonePairCancel(_) => "phone-pair-cancel",
            Self::PhonePairConfirm(_) => "phone-pair-confirm",
            Self::PhonePairInspect(_) => "phone-pair-inspect",
            Self::PhoneRevoke(_) => "phone-revoke",
            Self::PhoneList(_) => "phone-list",
            Self::PhoneStatus(_) => "phone-status",
            Self::PhoneCosignerExport(_) => "phone-cosigner-export",
            Self::PhoneCosignManifest(_) => "phone-cosign-manifest",
            Self::PhoneAuthorize(_) => "phone-authorize",
            Self::Status(_) => "status",
            Self::Preview(_) => "preview",
            Self::Purge(_) => "purge",
            Self::Stop(_) => "stop",
            Self::Cleanup(_) => "cleanup",
        }
    }
    /// # Errors
    ///
    /// Returns an error on invalid configuration or missing collected comparison input.
    /// This conversion performs no I/O; CLI invocation collects stdin separately.
    pub fn into_request(self) -> eyre::Result<AppRequest> {
        self.into_request_with_comparison(None)
    }

    pub(crate) fn into_request_with_comparison(
        self,
        comparison: Option<PairingCode>,
    ) -> eyre::Result<AppRequest> {
        Ok(match self {
            Self::PhoneConfigure(args) => AppRequest::PhoneConfig(args.into_request()?),
            Self::PhoneConfigShow(args) => AppRequest::PhoneConfig(args.into_request()?),
            Self::PhoneConfigValidate(args) => AppRequest::PhoneConfig(args.into_request()?),
            Self::Setup(args) => args.into_request()?,
            Self::Start(args) => args.into_request()?,
            Self::Serve(args) => args.into_request()?,
            Self::Autostart(args) => args.into_request()?,
            Self::Config(args) => AppRequest::Preferences(args.into_request()?),
            Self::Grants(args) => args.into_request()?,
            Self::SigningProfile(args) => AppRequest::SigningProfile(args.into_request()?),
            Self::Sign(args) => args.into_request()?,
            Self::Status(_) => AppRequest::Status,
            Self::PhonePair(_) => AppRequest::PhonePair,
            Self::PhonePairCancel(args) => args.into_request()?,
            Self::PhonePairConfirm(args) => args.into_request(comparison)?,
            Self::PhonePairInspect(args) => args.into_request()?,
            Self::PhoneRevoke(_) => AppRequest::PhoneRevoke,
            Self::PhoneList(_) => AppRequest::PhoneList,
            Self::PhoneStatus(_) => AppRequest::PhoneStatus,
            Self::PhoneCosignerExport(_) => AppRequest::PhoneCosignerExport,
            Self::PhoneCosignManifest(args) => args.into_request()?,
            Self::PhoneAuthorize(args) => AppRequest::PhoneAuthorize(args.into_request()?),
            Self::Preview(args) => args.into_request(),
            Self::Stop(args) => args.into_request(),
            Self::Purge(args) => args.into_request()?,
            Self::Cleanup(args) => args.into_request()?,
        })
    }
}
