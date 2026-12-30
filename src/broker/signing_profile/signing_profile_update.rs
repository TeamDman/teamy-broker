/// Partial non-secret updates applied by `teamy-broker signing-profile set`.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct SigningProfileUpdate {
    pub account: Option<String>,
    pub service_update_pfx_ref: Option<String>,
    pub service_update_passphrase_ref: Option<String>,
    pub service_update_thumbprint_sha256: Option<String>,
    pub service_update_label: Option<String>,
    pub app_signing_pfx_ref: Option<String>,
    pub app_signing_passphrase_ref: Option<String>,
    pub app_signing_thumbprint_sha256: Option<String>,
    pub app_signing_label: Option<String>,
    pub timestamp_url: Option<String>,
    pub signtool_path: Option<String>,
    pub android_signing_keystore_ref: Option<String>,
    pub android_signing_passphrase_ref: Option<String>,
    pub android_signing_alias: Option<String>,
    pub android_signing_cert_sha256: Option<String>,
    pub android_signing_label: Option<String>,
    pub android_sdk_root: Option<String>,
    pub java_bin: Option<String>,
    pub root_ca_pfx_ref: Option<String>,
    pub root_ca_passphrase_ref: Option<String>,
    pub root_ca_thumbprint_sha256: Option<String>,
    pub root_ca_label: Option<String>,
}

impl SigningProfileUpdate {
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.account.is_none()
            && self.service_update_pfx_ref.is_none()
            && self.service_update_passphrase_ref.is_none()
            && self.service_update_thumbprint_sha256.is_none()
            && self.service_update_label.is_none()
            && self.app_signing_pfx_ref.is_none()
            && self.app_signing_passphrase_ref.is_none()
            && self.app_signing_thumbprint_sha256.is_none()
            && self.app_signing_label.is_none()
            && self.timestamp_url.is_none()
            && self.signtool_path.is_none()
            && self.android_signing_keystore_ref.is_none()
            && self.android_signing_passphrase_ref.is_none()
            && self.android_signing_alias.is_none()
            && self.android_signing_cert_sha256.is_none()
            && self.android_signing_label.is_none()
            && self.android_sdk_root.is_none()
            && self.java_bin.is_none()
            && self.root_ca_pfx_ref.is_none()
            && self.root_ca_passphrase_ref.is_none()
            && self.root_ca_thumbprint_sha256.is_none()
            && self.root_ca_label.is_none()
    }
}
