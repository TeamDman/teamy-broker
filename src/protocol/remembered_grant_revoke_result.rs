use facet::Facet;

/// Result of revoking one or all remembered consent grants.
#[derive(Facet, Debug, Clone, Copy, PartialEq, Eq)]
pub struct RememberedGrantRevokeResult {
    pub revoked_count: u64,
}
