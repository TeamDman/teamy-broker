/// Partial non-secret updates applied by `teamy-broker signing-profile set`.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct SigningProfileUpdate {
    pub account: Option<String>,
    pub service_update_pfx_ref: Option<String>,
    pub service_update_passphrase_ref: Option<String>,
    pub service_update_thumbprint_sha256: Option<String>,
    pub app_signing_pfx_ref: Option<String>,
    pub app_signing_passphrase_ref: Option<String>,
    pub app_signing_thumbprint_sha256: Option<String>,
    pub timestamp_url: Option<String>,
    pub signtool_path: Option<String>,
}

impl SigningProfileUpdate {
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.account.is_none()
            && self.service_update_pfx_ref.is_none()
            && self.service_update_passphrase_ref.is_none()
            && self.service_update_thumbprint_sha256.is_none()
            && self.app_signing_pfx_ref.is_none()
            && self.app_signing_passphrase_ref.is_none()
            && self.app_signing_thumbprint_sha256.is_none()
            && self.timestamp_url.is_none()
            && self.signtool_path.is_none()
    }
}
