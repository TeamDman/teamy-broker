use crate::protocol::SensitivityTier;
use arbitrary::Arbitrary;
use facet::Facet;

/// Closed CLI signing tier selector; excludes `standard-secret` at argument parse time.
#[derive(Arbitrary, Facet, Clone, Copy, Debug, PartialEq, Eq)]
#[facet(rename_all = "kebab-case")]
#[repr(u8)]
pub enum SignTierArg {
    AppCodeSigning,
    PrivilegedServiceUpdate,
}

impl SignTierArg {
    #[must_use]
    pub const fn into_sensitivity_tier(self) -> SensitivityTier {
        match self {
            Self::AppCodeSigning => SensitivityTier::AppCodeSigning,
            Self::PrivilegedServiceUpdate => SensitivityTier::PrivilegedServiceUpdate,
        }
    }
}
