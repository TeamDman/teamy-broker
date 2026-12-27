/// Non-secret verification details returned by an [`super::ArtifactSigner`] after signing succeeds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignedArtifactOutput {
    pub signed_sha256: String,
    pub signer_thumbprint_sha256: String,
    pub signer_subject: String,
}
