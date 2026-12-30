use super::phone::PhonePairReport;
use super::phone::config::phone_config_report::PhoneConfigReport;
use super::phone_cosign_manifest_report::PhoneCosignManifestReport;
use super::preferences::PreferencesReport;
use super::setup::SetupReport;
use super::sign_command_report::SignCommandReport;
use super::signing_profile::SigningProfileReport;
use crate::platform::autostart::AutostartReport;
use crate::protocol::ApprovalPreviewResult;
use crate::protocol::PhoneCosignerInfo;
use crate::protocol::PhoneStatus;
use crate::protocol::RememberedGrantDetail;
use crate::protocol::RememberedGrantList;
use crate::protocol::RememberedGrantRevokeResult;
use crate::protocol::SignTlsResult;
use crate::protocol::Status;
use crate::protocol::pairing_comparison::PairingConfirmationResult;
use crate::protocol::pairing_comparison::PairingInspection;
use crate::ui::phone_wizard::PhoneWizardReport;
use facet::Facet;

/// Non-secret report returned by `teamy-broker start`.
#[derive(Debug, Facet, PartialEq, Eq)]
pub struct StartReport {
    pub started: bool,
    pub already_running: bool,
    pub running: bool,
}

/// Completed operation data. Formatting and process presentation belong to the caller.
#[derive(Debug)]
pub enum AppResult {
    Completed,
    Setup(SetupReport),
    Start(StartReport),
    Autostart(AutostartReport),
    Status(Status),
    RememberedGrants(RememberedGrantList),
    RememberedGrant(RememberedGrantDetail),
    RememberedGrantsRevoked(RememberedGrantRevokeResult),
    PhoneStatus(PhoneStatus),
    PhonePair(PhonePairReport),
    PhoneWizard(PhoneWizardReport),
    PhoneCosignerInfo(PhoneCosignerInfo),
    PhoneCosignManifest(PhoneCosignManifestReport),
    PhoneConfig(PhoneConfigReport),
    Preferences(PreferencesReport),
    SigningProfile(Box<SigningProfileReport>),
    SignArtifact(SignCommandReport),
    SignTls(SignTlsResult),
    PairingInspection(PairingInspection),
    PairingConfirmation(PairingConfirmationResult),
    ApprovalPreview(ApprovalPreviewResult),
    PreviewProposal,
}
