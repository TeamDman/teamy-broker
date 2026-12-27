use crate::paths::AppHome;
use std::path::PathBuf;

/// Validated `teamy-broker sign-apk` command request before profile resolution and IPC dispatch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignApkCommandRequest {
    pub artifact_path: PathBuf,
    pub output_path: Option<PathBuf>,
    pub target_app: String,
    pub purpose: String,
    pub requesting_app: String,
    pub account: Option<String>,
    pub keystore_secret_ref: Option<String>,
    pub passphrase_secret_ref: Option<String>,
    pub alias: Option<String>,
    pub expected_signer_sha256: Option<String>,
    pub app_home: Option<AppHome>,
}
