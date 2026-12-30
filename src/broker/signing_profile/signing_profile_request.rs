use super::SigningProfile;
use super::SigningProfileAction;
use super::SigningProfileReport;
use super::SigningProfileUpdate;
use crate::paths::AppHome;
use std::path::PathBuf;

/// Validated `signing-profile` request. Resolves `AppHome` only when invoked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SigningProfileRequest {
    home: Option<AppHome>,
    action: SigningProfileAction,
}

impl SigningProfileRequest {
    /// Construct and validate a signing profile request without performing filesystem I/O.
    ///
    /// # Errors
    /// Rejects relative `home`, empty `set` updates, or invalid non-secret field formats.
    pub fn new(home: Option<PathBuf>, action: SigningProfileAction) -> eyre::Result<Self> {
        eyre::ensure!(
            home.as_ref().is_none_or(|path| path.is_absolute()),
            "application home must be an absolute path"
        );
        if let SigningProfileAction::Set(update) = &action {
            eyre::ensure!(
                !update.is_empty(),
                "specify at least one signing profile field to update"
            );
            let probe = apply_update(SigningProfile::default(), update.as_ref().clone());
            probe.validate()?;
        }
        Ok(Self {
            home: home.map(AppHome),
            action,
        })
    }

    /// Execute the profile operation against `AppHome\signing-profile.json`.
    ///
    /// # Errors
    /// Returns load, validation, or atomic persistence errors.
    pub fn invoke(self) -> eyre::Result<SigningProfileReport> {
        let home = self.home.map_or_else(AppHome::resolve, Ok)?;
        match self.action {
            SigningProfileAction::Show => {
                let loaded = SigningProfile::load_optional(&home)?;
                Ok(SigningProfileReport::new(
                    loaded.clone().unwrap_or_default(),
                    loaded.is_some(),
                    false,
                ))
            }
            SigningProfileAction::Set(update) => {
                let existing = SigningProfile::load_optional(&home)?.unwrap_or_default();
                let next = apply_update(existing, *update);
                next.validate()?;
                let changed = next.save(&home)?;
                Ok(SigningProfileReport::new(next, true, changed))
            }
            SigningProfileAction::Clear => {
                let changed = SigningProfile::remove(&home)?;
                Ok(SigningProfileReport::new(
                    SigningProfile::default(),
                    false,
                    changed,
                ))
            }
        }
    }
}

fn apply_update(mut profile: SigningProfile, update: SigningProfileUpdate) -> SigningProfile {
    if let Some(value) = update.account {
        profile.account = Some(value);
    }
    if let Some(value) = update.service_update_pfx_ref {
        profile.service_update_pfx_ref = Some(value);
    }
    if let Some(value) = update.service_update_passphrase_ref {
        profile.service_update_passphrase_ref = Some(value);
    }
    if let Some(value) = update.service_update_thumbprint_sha256 {
        profile.service_update_thumbprint_sha256 = Some(value.to_ascii_uppercase());
    }
    if let Some(value) = update.service_update_label {
        profile.service_update_label = Some(value);
    }
    if let Some(value) = update.app_signing_pfx_ref {
        profile.app_signing_pfx_ref = Some(value);
    }
    if let Some(value) = update.app_signing_passphrase_ref {
        profile.app_signing_passphrase_ref = Some(value);
    }
    if let Some(value) = update.app_signing_thumbprint_sha256 {
        profile.app_signing_thumbprint_sha256 = Some(value.to_ascii_uppercase());
    }
    if let Some(value) = update.app_signing_label {
        profile.app_signing_label = Some(value);
    }
    if let Some(value) = update.timestamp_url {
        profile.timestamp_url = Some(value);
    }
    if let Some(value) = update.signtool_path {
        profile.signtool_path = Some(value);
    }
    if let Some(value) = update.android_signing_keystore_ref {
        profile.android_signing_keystore_ref = Some(value);
    }
    if let Some(value) = update.android_signing_passphrase_ref {
        profile.android_signing_passphrase_ref = Some(value);
    }
    if let Some(value) = update.android_signing_alias {
        profile.android_signing_alias = Some(value);
    }
    if let Some(value) = update.android_signing_cert_sha256 {
        profile.android_signing_cert_sha256 = Some(value.to_ascii_uppercase());
    }
    if let Some(value) = update.android_signing_label {
        profile.android_signing_label = Some(value);
    }
    if let Some(value) = update.android_sdk_root {
        profile.android_sdk_root = Some(value);
    }
    if let Some(value) = update.java_bin {
        profile.java_bin = Some(value);
    }
    if let Some(value) = update.root_ca_pfx_ref {
        profile.root_ca_pfx_ref = Some(value);
    }
    if let Some(value) = update.root_ca_passphrase_ref {
        profile.root_ca_passphrase_ref = Some(value);
    }
    if let Some(value) = update.root_ca_thumbprint_sha256 {
        profile.root_ca_thumbprint_sha256 = Some(value.to_ascii_uppercase());
    }
    if let Some(value) = update.root_ca_label {
        profile.root_ca_label = Some(value);
    }
    profile
}
