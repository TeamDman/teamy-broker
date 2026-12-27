use crate::protocol::pairing_comparison::PairingCode;

/// User-triggered side effect dispatched by the wizard state machine.
#[derive(Debug)]
pub enum PhoneWizardAction {
    StartBroker,
    CopyConnectionString,
    ArmPairing,
    ConfirmComparison {
        attempt_id: String,
        code: PairingCode,
    },
    CancelPairing {
        attempt_id: String,
    },
    RevokePhone,
    CopyUpgradeCommand,
    Refresh,
    Quit,
    Cancel,
}
