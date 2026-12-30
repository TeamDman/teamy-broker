use crate::paths::AppHome;
use std::path::PathBuf;

/// Validated `teamy-broker sign-tls` command request before profile resolution and IPC dispatch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignTlsCommandRequest {
    pub cert_out: PathBuf,
    pub key_out: PathBuf,
    pub target_app: String,
    pub purpose: String,
    pub common_name: String,
    pub dns_names: Vec<String>,
    pub ip_addresses: Vec<String>,
    pub validity_days: u16,
    pub requesting_app: String,
    pub account: Option<String>,
    pub ca_pfx_secret_ref: Option<String>,
    pub ca_passphrase_secret_ref: Option<String>,
    pub expected_ca_sha256: Option<String>,
    pub app_home: Option<AppHome>,
}
