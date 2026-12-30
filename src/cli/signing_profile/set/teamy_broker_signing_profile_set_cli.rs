use crate::broker::signing_profile::SigningProfileAction;
use crate::broker::signing_profile::SigningProfileRequest;
use crate::broker::signing_profile::SigningProfileUpdate;
use arbitrary::Arbitrary;
use facet::Facet;
use figue as args;
use std::path::PathBuf;

#[derive(Facet, Arbitrary, Debug, PartialEq)]
#[facet(rename_all = "kebab-case")]
pub struct SigningProfileSetArgs {
    /// Default 1Password account identifier used for signing operations.
    #[facet(args::named)]
    pub account: Option<String>,
    /// Tier 1 privileged-service-update PFX `op://...` reference (non-secret).
    #[facet(args::named)]
    pub service_update_pfx_ref: Option<String>,
    /// Tier 1 privileged-service-update passphrase `op://...` reference (non-secret).
    #[facet(args::named)]
    pub service_update_passphrase_ref: Option<String>,
    /// Tier 1 public leaf certificate SHA-256 thumbprint (64 hex chars).
    #[facet(args::named)]
    pub service_update_thumbprint_sha256: Option<String>,
    /// Optional human-readable display label for the Tier 1 service-update signing item (non-secret).
    #[facet(args::named)]
    pub service_update_label: Option<String>,
    /// Tier 2 app & script signing PFX `op://...` reference (non-secret).
    #[facet(args::named)]
    pub app_signing_pfx_ref: Option<String>,
    /// Tier 2 app & script signing passphrase `op://...` reference (non-secret).
    #[facet(args::named)]
    pub app_signing_passphrase_ref: Option<String>,
    /// Tier 2 public leaf certificate SHA-256 thumbprint (64 hex chars).
    #[facet(args::named)]
    pub app_signing_thumbprint_sha256: Option<String>,
    /// Optional human-readable display label for the Tier 2 app-signing item (non-secret).
    #[facet(args::named)]
    pub app_signing_label: Option<String>,
    /// Optional default RFC 3161 HTTPS timestamp server URL.
    #[facet(args::named)]
    pub timestamp_url: Option<String>,
    /// Optional explicit absolute path to Windows SDK `signtool.exe`.
    #[facet(args::named)]
    pub signtool_path: Option<String>,
    /// Android APK PKCS#12 keystore base64 `op://...` reference (non-secret).
    #[facet(args::named)]
    pub android_signing_keystore_ref: Option<String>,
    /// Android APK keystore passphrase `op://...` reference (non-secret).
    #[facet(args::named)]
    pub android_signing_passphrase_ref: Option<String>,
    /// Android APK keystore entry alias (e.g. `teamy-broker-release`).
    #[facet(args::named)]
    pub android_signing_alias: Option<String>,
    /// Expected Android APK signer certificate SHA-256 fingerprint (64 hex chars).
    #[facet(args::named)]
    pub android_signing_cert_sha256: Option<String>,
    /// Optional human-readable display label for the Android APK signing item (non-secret).
    #[facet(args::named)]
    pub android_signing_label: Option<String>,
    /// Optional explicit absolute path to the Android SDK root directory.
    #[facet(args::named)]
    pub android_sdk_root: Option<String>,
    /// Optional explicit absolute path to the JDK `bin` directory or `java.exe`.
    #[facet(args::named)]
    pub java_bin: Option<String>,
    /// Root CA PKCS#12/PFX base64 `op://...` reference for `sign-tls` (non-secret).
    #[facet(args::named)]
    pub root_ca_pfx_ref: Option<String>,
    /// Root CA PKCS#12/PFX passphrase `op://...` reference for `sign-tls` (non-secret).
    #[facet(args::named)]
    pub root_ca_passphrase_ref: Option<String>,
    /// Expected Root CA certificate SHA-256 thumbprint (64 hex chars).
    #[facet(args::named)]
    pub root_ca_thumbprint_sha256: Option<String>,
    /// Optional human-readable display label for the Root CA item (non-secret).
    #[facet(args::named)]
    pub root_ca_label: Option<String>,
    /// Explicit absolute configuration directory; defaults to the application home.
    #[facet(args::named)]
    pub app_home: Option<String>,
}

impl SigningProfileSetArgs {
    /// # Errors
    /// Rejects empty updates, relative homes, or invalid non-secret reference/thumbprint formats.
    pub fn into_request(self) -> eyre::Result<SigningProfileRequest> {
        SigningProfileRequest::new(
            self.app_home.map(PathBuf::from),
            SigningProfileAction::Set(Box::new(SigningProfileUpdate {
                account: self.account,
                service_update_pfx_ref: self.service_update_pfx_ref,
                service_update_passphrase_ref: self.service_update_passphrase_ref,
                service_update_thumbprint_sha256: self.service_update_thumbprint_sha256,
                service_update_label: self.service_update_label,
                app_signing_pfx_ref: self.app_signing_pfx_ref,
                app_signing_passphrase_ref: self.app_signing_passphrase_ref,
                app_signing_thumbprint_sha256: self.app_signing_thumbprint_sha256,
                app_signing_label: self.app_signing_label,
                timestamp_url: self.timestamp_url,
                signtool_path: self.signtool_path,
                android_signing_keystore_ref: self.android_signing_keystore_ref,
                android_signing_passphrase_ref: self.android_signing_passphrase_ref,
                android_signing_alias: self.android_signing_alias,
                android_signing_cert_sha256: self.android_signing_cert_sha256,
                android_signing_label: self.android_signing_label,
                android_sdk_root: self.android_sdk_root,
                java_bin: self.java_bin,
                root_ca_pfx_ref: self.root_ca_pfx_ref,
                root_ca_passphrase_ref: self.root_ca_passphrase_ref,
                root_ca_thumbprint_sha256: self.root_ca_thumbprint_sha256,
                root_ca_label: self.root_ca_label,
            })),
        )
    }
}
