use super::SensitivityTier;
use facet::Facet;

/// Non-secret summary of one active remembered consent grant.
///
/// Intentionally omits credential bytes.
#[derive(Facet, Debug, Clone, PartialEq, Eq)]
pub struct RememberedGrantSummary {
    pub id: String,
    pub requesting_app: String,
    pub account: String,
    pub secret_ref: String,
    pub destination: String,
    pub purpose: String,
    #[facet(default, skip_serializing_if = Option::is_none)]
    pub sensitivity_tier: Option<SensitivityTier>,
    pub created_unix_ms: u64,
    pub expires_unix_ms: u64,
    pub remaining_secs: u64,
}
