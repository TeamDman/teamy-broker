use super::GrantId;

/// Explicit revocation target for remembered consent grants.
#[derive(Debug, PartialEq, Eq)]
pub enum GrantRevokeScope {
    All,
    Grant(GrantId),
}
