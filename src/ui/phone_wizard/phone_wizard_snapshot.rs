use crate::broker::phone::config::PhoneConnectionString;
use crate::protocol::PhoneCosignerInfo;
use crate::protocol::PhoneStatus;
use crate::protocol::pairing_comparison::PairingInspection;
use std::fmt;

/// Point-in-time snapshot collected from the local profile and broker IPC.
#[derive(Default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "Independent point-in-time readiness flags collected from local config and broker status"
)]
pub struct PhoneWizardSnapshot {
    pub broker_running: bool,
    pub broker_error: Option<String>,
    pub profile_configured: bool,
    pub java_available: bool,
    pub pairing_runtime_available: bool,
    pub connection_string: Option<PhoneConnectionString>,
    pub phone_status: Option<PhoneStatus>,
    pub pairing_inspection: Option<PairingInspection>,
    pub cosigner_info: Option<PhoneCosignerInfo>,
}

impl fmt::Debug for PhoneWizardSnapshot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PhoneWizardSnapshot")
            .field("broker_running", &self.broker_running)
            .field("broker_error", &self.broker_error)
            .field("profile_configured", &self.profile_configured)
            .field("java_available", &self.java_available)
            .field("pairing_runtime_available", &self.pairing_runtime_available)
            .field("connection_string", &self.connection_string)
            .field("phone_status", &self.phone_status)
            .field("pairing_inspection", &self.pairing_inspection)
            .field("cosigner_info", &self.cosigner_info)
            .finish()
    }
}
