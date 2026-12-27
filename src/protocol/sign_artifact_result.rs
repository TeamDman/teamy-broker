use super::SensitivityTier;
use facet::Facet;

/// Non-secret verification metadata returned after broker-internal artifact signing succeeds.
#[derive(Facet, Debug, Clone, PartialEq, Eq)]
pub struct SignArtifactResult {
    pub signed_sha256: String,
    pub signer_thumbprint_sha256: String,
    pub signer_subject: String,
    pub tier: SensitivityTier,
    pub used_remembered_grant: bool,
    #[facet(default, skip_serializing_if = Option::is_none)]
    pub grant_expires_unix_ms: Option<u64>,
}
