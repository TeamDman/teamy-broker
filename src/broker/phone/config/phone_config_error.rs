use std::error::Error;
use std::fmt;

/// Local configuration failures with safe, actionable process-boundary messages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhoneConfigError {
    RelativeHome,
    MissingOrInvalidProfile,
    JavaUnavailable,
    PairingRuntimeUnavailable,
    BrokerActive,
    ProtectedIdentityUnavailable,
    PairedProfileChange,
    PublicationFailed,
}

impl PhoneConfigError {
    #[must_use]
    pub const fn message(self) -> &'static str {
        match self {
            Self::RelativeHome => "Application home must be an absolute path",
            Self::MissingOrInvalidProfile => {
                "Phone profile is missing or invalid; run teamy-broker phone configure"
            }
            Self::JavaUnavailable => "Configured Java executable is unavailable",
            Self::PairingRuntimeUnavailable => {
                "Pairing runtime files are missing beside teamy-broker.exe; run .\\install.ps1 or .\\package-broker.ps1 and restart the broker"
            }
            Self::BrokerActive => "Stop the broker before changing phone configuration",
            Self::ProtectedIdentityUnavailable => {
                "Protected phone identity is unavailable; configuration was not changed"
            }
            Self::PairedProfileChange => "Phone is paired; revoke it before changing configuration",
            Self::PublicationFailed => {
                "Phone configuration could not be saved; previous settings remain"
            }
        }
    }
}

impl fmt::Display for PhoneConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.message())
    }
}

impl Error for PhoneConfigError {}
