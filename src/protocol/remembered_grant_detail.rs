use super::Backend;
use facet::Facet;

/// Full non-secret metadata for one active remembered consent grant.
///
/// Intentionally omits credential bytes.
#[derive(Facet, Debug, Clone, PartialEq, Eq)]
pub struct RememberedGrantDetail {
    pub id: String,
    pub requesting_app: String,
    pub account: String,
    pub secret_ref: String,
    pub destination: String,
    pub purpose: String,
    pub backend: Backend,
    pub created_unix_ms: u64,
    pub expires_unix_ms: u64,
    pub remaining_secs: u64,
    pub lease_duration_millis: u64,
}
