use std::path::PathBuf;

/// Validated `teamy-broker phone-cosign-manifest` command request before loading the manifest and contacting the broker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhoneCosignManifestCommandRequest {
    pub manifest_path: PathBuf,
    pub cosignature_out: Option<PathBuf>,
}
