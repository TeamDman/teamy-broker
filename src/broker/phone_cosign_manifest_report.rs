use crate::platform::atomic_file::replace_file;
use crate::protocol::PhoneCosignManifestResult;
use facet::Facet;
use std::fs;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::Path;
use uuid::Uuid;

/// Non-secret report emitted by `teamy-broker phone-cosign-manifest`.
#[derive(Facet, Debug, Clone, PartialEq, Eq)]
pub struct PhoneCosignManifestReport {
    pub cosignature_b64: String,
    pub cosigner_spki_b64: String,
    pub cosigner_spki_sha256: String,
    pub manifest_sha256: String,
    #[facet(default, skip_serializing_if = Option::is_none)]
    pub cosignature_path: Option<String>,
}

impl PhoneCosignManifestReport {
    #[must_use]
    pub fn from_result(
        result: PhoneCosignManifestResult,
        cosignature_path: Option<String>,
    ) -> Self {
        Self {
            cosignature_b64: result.cosignature_b64,
            cosigner_spki_b64: result.cosigner_spki_b64,
            cosigner_spki_sha256: result.cosigner_spki_sha256,
            manifest_sha256: result.manifest_sha256,
            cosignature_path,
        }
    }
}

/// Atomically publish a raw Base64 ECDSA P-256 co-signature to `destination`.
///
/// # Errors
/// Fails if `destination` is not absolute, parent creation fails, or atomic replacement fails.
pub fn write_cosignature_b64(destination: &Path, cosignature_b64: &str) -> eyre::Result<()> {
    eyre::ensure!(
        destination.is_absolute(),
        "cosignature output path must be absolute"
    );
    eyre::ensure!(
        !cosignature_b64.is_empty() && !cosignature_b64.chars().any(char::is_whitespace),
        "cosignature must be canonical NO_WRAP base64"
    );
    let parent = destination
        .parent()
        .ok_or_else(|| eyre::eyre!("cosignature parent directory unavailable"))?;
    fs::create_dir_all(parent)?;
    let temporary = parent.join(format!("cosignature-{}.tmp", Uuid::new_v4()));
    let result = (|| -> eyre::Result<()> {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)?;
        file.write_all(cosignature_b64.as_bytes())?;
        file.sync_all()?;
        drop(file);
        replace_file(&temporary, destination).map_err(Into::into)
    })();
    let _ = fs::remove_file(&temporary);
    result
}
