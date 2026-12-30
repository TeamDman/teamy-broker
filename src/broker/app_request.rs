use super::grants::GrantId;
use super::grants::GrantRevokeScope;
use super::lease_id::LeaseId;
use super::pairing_attempt_id::PairingAttemptId;
use super::phone_authorization_request::PhoneAuthorizationRequest;
use super::phone_cosign_manifest_command_request::PhoneCosignManifestCommandRequest;
use super::purge_scope::PurgeScope;
use super::sign_apk_command_request::SignApkCommandRequest;
use super::sign_command_request::SignCommandRequest;
use super::sign_tls_command_request::SignTlsCommandRequest;
use super::signing_profile::SigningProfileRequest;
use crate::broker::phone::config::phone_config_request::PhoneConfigRequest;
use crate::broker::preferences::PreferencesRequest;
use crate::protocol::pairing_comparison::PairingCode;
use crate::ui::phone_wizard::PhoneWizardRequest;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AutostartAction {
    Status,
    Enable,
    Disable,
}

#[derive(Debug)]
pub enum AppRequest {
    PhoneConfig(PhoneConfigRequest),
    Preferences(PreferencesRequest),
    SigningProfile(SigningProfileRequest),
    SignArtifact(Box<SignCommandRequest>),
    SignApk(Box<SignApkCommandRequest>),
    SignTls(Box<SignTlsCommandRequest>),
    Setup {
        op_executable: PathBuf,
    },
    Start {
        op_executable: Option<PathBuf>,
        no_tray: bool,
    },
    Serve {
        op_executable: Option<PathBuf>,
        no_tray: bool,
    },
    Autostart(AutostartAction),
    Status,
    StopWhenIdle,
    StopForce,
    Purge(PurgeScope),
    GrantsList,
    GrantsShow(GrantId),
    GrantsRevoke(GrantRevokeScope),
    Cleanup(LeaseId),
    PreviewProposal,
    ApprovalPreview,
    PhonePair,
    PhoneRevoke,
    PhoneList,
    PhoneStatus,
    PhoneWizard(PhoneWizardRequest),
    PhoneCosignerExport,
    PhoneCosignManifest(PhoneCosignManifestCommandRequest),
    PhoneAuthorize(PhoneAuthorizationRequest),
    PairingInspect(PairingAttemptId),
    PairingCancel(PairingAttemptId),
    PairingConfirm {
        attempt_id: PairingAttemptId,
        code: PairingCode,
    },
}
