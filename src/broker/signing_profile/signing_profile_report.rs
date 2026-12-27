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
    pub app_signing_pfx_ref: Option<String>,
    #[facet(default, skip_serializing_if = Option::is_none)]
    pub app_signing_passphrase_ref: Option<String>,
    #[facet(default, skip_serializing_if = Option::is_none)]
    pub app_signing_thumbprint_sha256: Option<String>,
    #[facet(default, skip_serializing_if = Option::is_none)]
    pub timestamp_url: Option<String>,
    #[facet(default, skip_serializing_if = Option::is_none)]
    pub signtool_path: Option<String>,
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
            app_signing_pfx_ref: profile.app_signing_pfx_ref,
            app_signing_passphrase_ref: profile.app_signing_passphrase_ref,
            app_signing_thumbprint_sha256: profile.app_signing_thumbprint_sha256,
            timestamp_url: profile.timestamp_url,
            signtool_path: profile.signtool_path,
        }
    }
}
