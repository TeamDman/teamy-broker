use super::SignedArtifactOutput;
use crate::protocol::SignArtifactRequest;
use std::pin::Pin;

/// Injectable broker-side Authenticode artifact signer.
///
/// Implementations receive the validated signing request together with ephemeral PFX base64
/// and passphrase slices owned inside the broker, and must never log or persist key material.
pub trait ArtifactSigner: Send + Sync {
    /// Sign the artifact identified by `request` and return non-secret verification metadata.
    fn sign<'a>(
        &'a self,
        request: &'a SignArtifactRequest,
        pfx_base64: &'a [u8],
        passphrase: &'a [u8],
    ) -> Pin<Box<dyn Future<Output = eyre::Result<SignedArtifactOutput>> + Send + 'a>>;
}
