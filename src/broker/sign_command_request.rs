use super::sign_manifest_spec::SignManifestSpec;
use crate::paths::AppHome;
use crate::protocol::SensitivityTier;
use std::path::PathBuf;

/// Validated `teamy-broker sign` command request before profile resolution and IPC dispatch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignCommandRequest {
    pub artifact_path: PathBuf,
    pub tier: SensitivityTier,
    pub target_app: String,
    pub purpose: String,
    pub requesting_app: String,
    pub account: Option<String>,
    pub pfx_secret_ref: Option<String>,
    pub passphrase_secret_ref: Option<String>,
    pub timestamp_url: Option<String>,
    pub app_home: Option<AppHome>,
    pub manifest: Option<SignManifestSpec>,
    pub phone_cosign: bool,
    pub cosignature_out: Option<PathBuf>,
}
