use super::SIGNING_PROFILE_SCHEMA_VERSION;
use super::SigningProfile;
use crate::broker::preferences::PreferencesSource;
use facet::Facet;

/// Non-secret report returned by `teamy-broker signing-profile` subcommands.
#[derive(Facet, Debug, Clone, PartialEq, Eq)]
pub struct SigningProfileReport {
    pub schema_version: u32,
    pub source: PreferencesSource,
    pub changed: bool,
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

impl SigningProfileReport {
    #[must_use]
    pub fn new(profile: SigningProfile, from_file: bool, changed: bool) -> Self {
        Self {
            schema_version: SIGNING_PROFILE_SCHEMA_VERSION,
            source: if from_file {
                PreferencesSource::File
            } else {
                PreferencesSource::Default
            },
            changed,
            account: profile.account,
            service_update_pfx_ref: profile.service_update_pfx_ref,
            service_update_passphrase_ref: profile.service_update_passphrase_ref,
            service_update_thumbprint_sha256: profile.service_update_thumbprint_sha256,
            service_update_label: profile.service_update_label,
            app_signing_pfx_ref: profile.app_signing_pfx_ref,
            app_signing_passphrase_ref: profile.app_signing_passphrase_ref,
            app_signing_thumbprint_sha256: profile.app_signing_thumbprint_sha256,
            app_signing_label: profile.app_signing_label,
            timestamp_url: profile.timestamp_url,
            signtool_path: profile.signtool_path,
            android_signing_keystore_ref: profile.android_signing_keystore_ref,
            android_signing_passphrase_ref: profile.android_signing_passphrase_ref,
            android_signing_alias: profile.android_signing_alias,
            android_signing_cert_sha256: profile.android_signing_cert_sha256,
            android_signing_label: profile.android_signing_label,
            android_sdk_root: profile.android_sdk_root,
            java_bin: profile.java_bin,
            root_ca_pfx_ref: profile.root_ca_pfx_ref,
            root_ca_passphrase_ref: profile.root_ca_passphrase_ref,
            root_ca_thumbprint_sha256: profile.root_ca_thumbprint_sha256,
            root_ca_label: profile.root_ca_label,
        }
    }
}
