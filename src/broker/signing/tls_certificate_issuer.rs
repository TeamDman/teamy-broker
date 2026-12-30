use crate::protocol::SignTlsRequest;
use crate::protocol::SignTlsResult;
use std::pin::Pin;

/// Injectable broker-side local TLS leaf certificate issuer.
///
/// Implementations receive the validated TLS request together with ephemeral Root CA PKCS#12/PFX
/// base64 and passphrase slices owned inside the broker, and must never log or leak key material.
pub trait TlsCertificateIssuer: Send + Sync {
    /// Issue a loopback TLS leaf certificate signed by the Root CA and return non-secret metadata.
    fn issue<'a>(
        &'a self,
        request: &'a SignTlsRequest,
        ca_pfx_base64: &'a [u8],
        passphrase: &'a [u8],
    ) -> Pin<Box<dyn Future<Output = eyre::Result<SignTlsResult>> + Send + 'a>>;
}
