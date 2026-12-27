use crate::protocol::SensitivityTier;
use crate::protocol::SignArtifactResult;
use facet::Facet;

/// Non-secret report emitted by `teamy-broker sign`.
#[derive(Facet, Debug, Clone, PartialEq, Eq)]
pub struct SignCommandReport {
    pub signed_sha256: String,
    pub signer_thumbprint_sha256: String,
    pub signer_subject: String,
    pub tier: SensitivityTier,
    pub used_remembered_grant: bool,
    #[facet(default, skip_serializing_if = Option::is_none)]
    pub grant_expires_unix_ms: Option<u64>,
    #[facet(default, skip_serializing_if = Option::is_none)]
    pub manifest_path: Option<String>,
    #[facet(default, skip_serializing_if = Option::is_none)]
    pub phone_cosignature_b64: Option<String>,
    #[facet(default, skip_serializing_if = Option::is_none)]
    pub phone_cosignature_path: Option<String>,
}

impl SignCommandReport {
    #[must_use]
    pub fn from_result(
        result: SignArtifactResult,
        manifest_path: Option<String>,
        phone_cosignature_b64: Option<String>,
        phone_cosignature_path: Option<String>,
    ) -> Self {
        Self {
            signed_sha256: result.signed_sha256,
            signer_thumbprint_sha256: result.signer_thumbprint_sha256,
            signer_subject: result.signer_subject,
            tier: result.tier,
            used_remembered_grant: result.used_remembered_grant,
            grant_expires_unix_ms: result.grant_expires_unix_ms,
            manifest_path,
            phone_cosignature_b64,
            phone_cosignature_path,
        }
    }
}
