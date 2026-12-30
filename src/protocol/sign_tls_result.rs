use super::SensitivityTier;
use facet::Facet;

/// Non-secret metadata returned over IPC after broker-internal local TLS certificate issuance succeeds.
#[derive(Facet, Debug, Clone, PartialEq, Eq)]
pub struct SignTlsResult {
    pub cert_path: String,
    pub key_path: String,
    pub leaf_thumbprint_sha256: String,
    pub ca_thumbprint_sha256: String,
    pub subject: String,
    pub sans: Vec<String>,
    pub not_before_utc: String,
    pub not_after_utc: String,
    pub tier: SensitivityTier,
}
