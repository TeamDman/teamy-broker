use crate::broker::app_request::AppRequest;
use arbitrary::Arbitrary;
use facet::Facet;

#[derive(Facet, Arbitrary, Debug, PartialEq)]
#[repr(u8)]
pub enum PhoneCosignerCommand {
    /// Export the paired phone's hardware ECDSA P-256 update co-signer public key (SPKI) and SHA-256 fingerprint.
    Export(super::export::PhoneCosignerExportArgs),
    /// Request a verified Phase 4 phone hardware ECDSA P-256 co-signature over a `SignedUpdateManifest` JSON file.
    Sign(super::sign::PhoneCosignerSignArgs),
}

impl PhoneCosignerCommand {
    #[must_use]
    pub const fn prefers_json(&self) -> bool {
        match self {
            Self::Export(args) => args.json,
            Self::Sign(args) => args.json,
        }
    }

    #[must_use]
    pub const fn name(&self) -> &'static str {
        match self {
            Self::Export(_) => "phone-cosigner-export",
            Self::Sign(_) => "phone-cosigner-sign",
        }
    }

    /// # Errors
    /// Rejects invalid manifest or cosignature output paths before contacting the broker.
    pub fn into_request(self) -> eyre::Result<AppRequest> {
        match self {
            Self::Export(_) => Ok(AppRequest::PhoneCosignerExport),
            Self::Sign(args) => args.into_request(),
        }
    }
}
