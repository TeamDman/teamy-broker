use std::path::PathBuf;

/// Validated Tier 1 update manifest generation parameters for `teamy-broker sign --manifest-out`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignManifestSpec {
    pub manifest_out: PathBuf,
    pub target_service: String,
    pub app_version: String,
    pub git_revision: String,
    pub build_unix_ms: Option<u64>,
    pub update_sequence: u64,
}
