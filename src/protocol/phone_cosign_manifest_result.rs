use facet::Facet;

/// Verified Phase 4 phone hardware ECDSA P-256 co-signature over a canonical `SignedUpdateManifest`.
#[derive(Facet, Debug, Clone, PartialEq, Eq)]
#[facet(deny_unknown_fields)]
pub struct PhoneCosignManifestResult {
    pub cosignature_b64: String,
    pub cosigner_spki_b64: String,
    pub cosigner_spki_sha256: String,
    pub manifest_sha256: String,
}
