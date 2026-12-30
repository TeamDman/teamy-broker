use super::signing_profile::SigningProfile;
use facet::Facet;

#[derive(Debug, Facet)]
#[facet(deny_unknown_fields)]
pub(super) struct SigningProfileV1 {
    pub schema_version: u32,
    #[facet(default, skip_serializing_if = Option::is_none)]
    pub account: Option<String>,
    #[facet(default, skip_serializing_if = Option::is_none)]
    pub service_update_pfx_ref: Option<String>,
    #[facet(default, skip_serializing_if = Option::is_none)]
    pub service_update_passphrase_ref: Option<String>,
    #[facet(default, skip_serializing_if = Option::is_none)]
    pub service_update_thumbprint_sha256: Option<String>,
    #[facet(default, skip_serializing_if = Option::is_none)]
    pub service_update_label: Option<String>,
    #[facet(default, skip_serializing_if = Option::is_none)]
    pub app_signing_pfx_ref: Option<String>,
    #[facet(default, skip_serializing_if = Option::is_none)]
    pub app_signing_passphrase_ref: Option<String>,
    #[facet(default, skip_serializing_if = Option::is_none)]
    pub app_signing_thumbprint_sha256: Option<String>,
    #[facet(default, skip_serializing_if = Option::is_none)]
    pub app_signing_label: Option<String>,
    #[facet(default, skip_serializing_if = Option::is_none)]
    pub timestamp_url: Option<String>,
    #[facet(default, skip_serializing_if = Option::is_none)]
    pub signtool_path: Option<String>,
    #[facet(default, skip_serializing_if = Option::is_none)]
    pub android_signing_keystore_ref: Option<String>,
    #[facet(default, skip_serializing_if = Option::is_none)]
    pub android_signing_passphrase_ref: Option<String>,
    #[facet(default, skip_serializing_if = Option::is_none)]
    pub android_signing_alias: Option<String>,
    #[facet(default, skip_serializing_if = Option::is_none)]
    pub android_signing_cert_sha256: Option<String>,
    #[facet(default, skip_serializing_if = Option::is_none)]
    pub android_signing_label: Option<String>,
    #[facet(default, skip_serializing_if = Option::is_none)]
    pub android_sdk_root: Option<String>,
    #[facet(default, skip_serializing_if = Option::is_none)]
    pub java_bin: Option<String>,
    #[facet(default, skip_serializing_if = Option::is_none)]
    pub root_ca_pfx_ref: Option<String>,
    #[facet(default, skip_serializing_if = Option::is_none)]
    pub root_ca_passphrase_ref: Option<String>,
    #[facet(default, skip_serializing_if = Option::is_none)]
    pub root_ca_thumbprint_sha256: Option<String>,
    #[facet(default, skip_serializing_if = Option::is_none)]
    pub root_ca_label: Option<String>,
}

impl SigningProfileV1 {
    pub const SCHEMA_VERSION: u32 = 1;

    pub(super) fn into_profile(self) -> eyre::Result<SigningProfile> {
        let profile = SigningProfile {
            account: self.account,
            service_update_pfx_ref: self.service_update_pfx_ref,
            service_update_passphrase_ref: self.service_update_passphrase_ref,
            service_update_thumbprint_sha256: self
                .service_update_thumbprint_sha256
                .map(|value| value.to_ascii_uppercase()),
            service_update_label: self.service_update_label,
            app_signing_pfx_ref: self.app_signing_pfx_ref,
            app_signing_passphrase_ref: self.app_signing_passphrase_ref,
            app_signing_thumbprint_sha256: self
                .app_signing_thumbprint_sha256
                .map(|value| value.to_ascii_uppercase()),
            app_signing_label: self.app_signing_label,
            timestamp_url: self.timestamp_url,
            signtool_path: self.signtool_path,
            android_signing_keystore_ref: self.android_signing_keystore_ref,
            android_signing_passphrase_ref: self.android_signing_passphrase_ref,
            android_signing_alias: self.android_signing_alias,
            android_signing_cert_sha256: self
                .android_signing_cert_sha256
                .map(|value| value.to_ascii_uppercase()),
            android_signing_label: self.android_signing_label,
            android_sdk_root: self.android_sdk_root,
            java_bin: self.java_bin,
            root_ca_pfx_ref: self.root_ca_pfx_ref,
            root_ca_passphrase_ref: self.root_ca_passphrase_ref,
            root_ca_thumbprint_sha256: self
                .root_ca_thumbprint_sha256
                .map(|value| value.to_ascii_uppercase()),
            root_ca_label: self.root_ca_label,
        };
        profile.validate()?;
        Ok(profile)
    }
}

impl From<&SigningProfile> for SigningProfileV1 {
    fn from(profile: &SigningProfile) -> Self {
        Self {
            schema_version: Self::SCHEMA_VERSION,
            account: profile.account.clone(),
            service_update_pfx_ref: profile.service_update_pfx_ref.clone(),
            service_update_passphrase_ref: profile.service_update_passphrase_ref.clone(),
            service_update_thumbprint_sha256: profile.service_update_thumbprint_sha256.clone(),
            service_update_label: profile.service_update_label.clone(),
            app_signing_pfx_ref: profile.app_signing_pfx_ref.clone(),
            app_signing_passphrase_ref: profile.app_signing_passphrase_ref.clone(),
            app_signing_thumbprint_sha256: profile.app_signing_thumbprint_sha256.clone(),
            app_signing_label: profile.app_signing_label.clone(),
            timestamp_url: profile.timestamp_url.clone(),
            signtool_path: profile.signtool_path.clone(),
            android_signing_keystore_ref: profile.android_signing_keystore_ref.clone(),
            android_signing_passphrase_ref: profile.android_signing_passphrase_ref.clone(),
            android_signing_alias: profile.android_signing_alias.clone(),
            android_signing_cert_sha256: profile.android_signing_cert_sha256.clone(),
            android_signing_label: profile.android_signing_label.clone(),
            android_sdk_root: profile.android_sdk_root.clone(),
            java_bin: profile.java_bin.clone(),
            root_ca_pfx_ref: profile.root_ca_pfx_ref.clone(),
            root_ca_passphrase_ref: profile.root_ca_passphrase_ref.clone(),
            root_ca_thumbprint_sha256: profile.root_ca_thumbprint_sha256.clone(),
            root_ca_label: profile.root_ca_label.clone(),
        }
    }
}
