/// Active stage of the guided desktop-to-phone onboarding and co-signer wizard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhoneWizardStep {
    BrokerStopped,
    ProfileMissing,
    UnpairedIdle,
    PairingArmed,
    ComparisonActive,
    PairedWaitingCosigner,
    PairedReady,
}

impl PhoneWizardStep {
    #[must_use]
    pub const fn slug(self) -> &'static str {
        match self {
            Self::BrokerStopped => "broker-stopped",
            Self::ProfileMissing => "profile-missing",
            Self::UnpairedIdle => "ready-to-pair",
            Self::PairingArmed => "pairing-armed",
            Self::ComparisonActive => "comparison-active",
            Self::PairedWaitingCosigner => "paired-waiting-cosigner",
            Self::PairedReady => "paired-ready",
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::BrokerStopped => "1. Start Broker Daemon",
            Self::ProfileMissing => "2. Configure Phone Profile",
            Self::UnpairedIdle => "3. Arm Pairing Window",
            Self::PairingArmed => "3. Waiting for Phone Connection",
            Self::ComparisonActive => "3. Verify 4-Group Pairing Code",
            Self::PairedWaitingCosigner => "4. Waiting for Hardware Co-Signer",
            Self::PairedReady => "4. Paired & Hardware Co-Signer Ready",
        }
    }
}
