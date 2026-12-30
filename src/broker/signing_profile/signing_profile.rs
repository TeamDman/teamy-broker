use super::signing_profile_preflight::SigningProfilePreflight;
use super::signing_profile_v1::SigningProfileV1;
use crate::paths::AppHome;
use crate::platform::atomic_file::replace_file;
use crate::protocol::SensitivityTier;
use std::fs;
use std::fs::File;
use std::fs::OpenOptions;
use std::io::ErrorKind;
use std::io::Read;
use std::io::Write;
use std::path::Path;
use std::str;
use uuid::Uuid;

pub const SIGNING_PROFILE_FILE_NAME: &str = "signing-profile.json";
pub const SIGNING_PROFILE_SCHEMA_VERSION: u32 = SigningProfileV1::SCHEMA_VERSION;
const MAX_SIGNING_PROFILE_BYTES: usize = 8192;

/// Non-secret code-signing profile stored in `AppHome\signing-profile.json`.
///
/// Stores only 1Password `op://` item references, public SHA-256 thumbprints, timestamp URL,
/// Android APK signing references/alias/fingerprint, and optional local tool path overrides —
/// never raw private keys or passphrases.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct SigningProfile {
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

impl SigningProfile {
    /// Validate every non-secret field in the profile.
    ///
    /// # Errors
    /// Rejects invalid `op://` references, malformed SHA-256 thumbprints, non-HTTPS timestamp URLs,
    /// relative `signtool_path`, dash-prefixed accounts, or control characters.
    pub fn validate(&self) -> eyre::Result<()> {
        if let Some(account) = &self.account {
            eyre::ensure!(
                !account.is_empty()
                    && account.len() <= 1024
                    && !account.chars().any(char::is_control)
                    && !account.starts_with('-'),
                "signing profile account is invalid"
            );
        }
        for reference in [
            self.service_update_pfx_ref.as_deref(),
            self.service_update_passphrase_ref.as_deref(),
            self.app_signing_pfx_ref.as_deref(),
            self.app_signing_passphrase_ref.as_deref(),
            self.android_signing_keystore_ref.as_deref(),
            self.android_signing_passphrase_ref.as_deref(),
            self.root_ca_pfx_ref.as_deref(),
            self.root_ca_passphrase_ref.as_deref(),
        ]
        .into_iter()
        .flatten()
        {
            validate_op_ref(reference)?;
        }
        for thumbprint in [
            self.service_update_thumbprint_sha256.as_deref(),
            self.app_signing_thumbprint_sha256.as_deref(),
            self.android_signing_cert_sha256.as_deref(),
            self.root_ca_thumbprint_sha256.as_deref(),
        ]
        .into_iter()
        .flatten()
        {
            eyre::ensure!(
                thumbprint.len() == 64 && thumbprint.bytes().all(|b| b.is_ascii_hexdigit()),
                "signing profile thumbprint must be 64 hexadecimal characters"
            );
        }
        if let Some(alias) = &self.android_signing_alias {
            eyre::ensure!(
                !alias.is_empty()
                    && alias.len() <= 256
                    && !alias.chars().any(char::is_control)
                    && !alias.starts_with('-'),
                "signing profile android_signing_alias is invalid"
            );
        }
        if let Some(url) = &self.timestamp_url {
            eyre::ensure!(
                !url.is_empty()
                    && url.len() <= 1024
                    && !url.chars().any(char::is_control)
                    && url.starts_with("https://"),
                "signing profile timestamp_url must start with https://"
            );
        }
        for (label, display_label) in [
            ("service_update_label", self.service_update_label.as_deref()),
            ("app_signing_label", self.app_signing_label.as_deref()),
            (
                "android_signing_label",
                self.android_signing_label.as_deref(),
            ),
            ("root_ca_label", self.root_ca_label.as_deref()),
        ] {
            if let Some(value) = display_label {
                eyre::ensure!(
                    !value.trim().is_empty()
                        && value.len() <= 256
                        && !value.chars().any(char::is_control),
                    "signing profile {label} is invalid"
                );
            }
        }
        for (label, path_value) in [
            ("signtool_path", self.signtool_path.as_deref()),
            ("android_sdk_root", self.android_sdk_root.as_deref()),
            ("java_bin", self.java_bin.as_deref()),
        ] {
            if let Some(raw_path) = path_value {
                eyre::ensure!(
                    !raw_path.is_empty()
                        && raw_path.len() <= 1024
                        && !raw_path.chars().any(char::is_control)
                        && Path::new(raw_path).is_absolute(),
                    "signing profile {label} must be an absolute path"
                );
            }
        }
        Ok(())
    }

    /// Return `(pfx_ref, passphrase_ref)` configured for `tier`.
    #[must_use]
    pub fn refs_for_tier(&self, tier: SensitivityTier) -> (Option<&str>, Option<&str>) {
        match tier {
            SensitivityTier::PrivilegedServiceUpdate => (
                self.service_update_pfx_ref.as_deref(),
                self.service_update_passphrase_ref.as_deref(),
            ),
            SensitivityTier::AppCodeSigning => (
                self.app_signing_pfx_ref.as_deref(),
                self.app_signing_passphrase_ref.as_deref(),
            ),
            SensitivityTier::LocalTlsCertificate => (
                self.root_ca_pfx_ref.as_deref(),
                self.root_ca_passphrase_ref.as_deref(),
            ),
            SensitivityTier::StandardSecret => (None, None),
        }
    }

    /// Return the configured human-readable display label matching `reference`, if any.
    #[must_use]
    pub fn label_for_reference(&self, reference: &str) -> Option<&str> {
        let matches_slot = |configured: Option<&str>| {
            configured
                .is_some_and(|item| item == reference || same_op_vault_and_item(item, reference))
        };
        if matches_slot(self.service_update_pfx_ref.as_deref())
            || matches_slot(self.service_update_passphrase_ref.as_deref())
        {
            return self.service_update_label.as_deref();
        }
        if matches_slot(self.app_signing_pfx_ref.as_deref())
            || matches_slot(self.app_signing_passphrase_ref.as_deref())
        {
            return self.app_signing_label.as_deref();
        }
        if matches_slot(self.android_signing_keystore_ref.as_deref())
            || matches_slot(self.android_signing_passphrase_ref.as_deref())
        {
            return self.android_signing_label.as_deref();
        }
        if matches_slot(self.root_ca_pfx_ref.as_deref())
            || matches_slot(self.root_ca_passphrase_ref.as_deref())
        {
            return self.root_ca_label.as_deref();
        }
        None
    }

    /// Non-destructively load `signing-profile.json` for approval dialog display labels.
    #[must_use]
    pub fn load_for_dialog() -> Option<Self> {
        AppHome::resolve()
            .ok()
            .and_then(|home| Self::load_for_dialog_in(&home))
    }

    /// Non-destructively load `signing-profile.json` from an explicit `AppHome`.
    #[must_use]
    pub fn load_for_dialog_in(home: &AppHome) -> Option<Self> {
        match Self::load_optional(home) {
            Ok(profile) => profile,
            Err(error) => {
                tracing::warn!(
                    %error,
                    "Could not load signing-profile.json for dialog display labels"
                );
                None
            }
        }
    }

    /// Load `signing-profile.json` from `home`, returning `Ok(None)` when absent.
    ///
    /// # Errors
    /// Returns I/O, size limit, UTF-8, unsupported schema, or validation errors.
    pub fn load_optional(home: &AppHome) -> eyre::Result<Option<Self>> {
        let path = home.file_path(SIGNING_PROFILE_FILE_NAME);
        let file = match File::open(&path) {
            Ok(file) => file,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        let mut bytes = Vec::new();
        file.take(u64::try_from(MAX_SIGNING_PROFILE_BYTES + 1)?)
            .read_to_end(&mut bytes)?;
        eyre::ensure!(
            bytes.len() <= MAX_SIGNING_PROFILE_BYTES,
            "signing profile exceeds the {MAX_SIGNING_PROFILE_BYTES}-byte size limit"
        );
        let text = str::from_utf8(&bytes)?;
        Self::parse_json(text).map(Some)
    }

    /// Parse and validate a versioned signing profile JSON document.
    ///
    /// # Errors
    /// Rejects unsupported schema versions, unknown fields, or invalid values.
    pub fn parse_json(input: &str) -> eyre::Result<Self> {
        let preflight: SigningProfilePreflight = facet_json::from_str(input)?;
        let version = preflight.schema_version()?;
        eyre::ensure!(
            version == SigningProfileV1::SCHEMA_VERSION,
            "unsupported signing profile schema_version {version}; supported version is {}",
            SigningProfileV1::SCHEMA_VERSION
        );
        let document: SigningProfileV1 = facet_json::from_str(input)?;
        document.into_profile()
    }

    /// Serialize this profile using schema v1.
    ///
    /// # Errors
    /// Rejects invalid values or documents exceeding the size limit.
    pub fn to_json(&self) -> eyre::Result<String> {
        self.validate()?;
        let encoded = facet_json::to_string_pretty(&SigningProfileV1::from(self))?;
        eyre::ensure!(
            encoded.len() <= MAX_SIGNING_PROFILE_BYTES,
            "signing profile exceeds the {MAX_SIGNING_PROFILE_BYTES}-byte size limit"
        );
        Ok(encoded)
    }

    /// Atomically publish `signing-profile.json` into `home`, returning whether bytes changed.
    ///
    /// # Errors
    /// Returns validation, directory creation, I/O, or atomic replacement errors.
    pub fn save(&self, home: &AppHome) -> eyre::Result<bool> {
        let encoded = self.to_json()?;
        let destination = home.file_path(SIGNING_PROFILE_FILE_NAME);
        match fs::read(&destination) {
            Ok(bytes) if bytes == encoded.as_bytes() => return Ok(false),
            Err(error) if error.kind() != ErrorKind::NotFound => return Err(error.into()),
            Ok(_) | Err(_) => {}
        }
        home.ensure_dir()?;
        let temporary = home.file_path(&format!("signing-profile-{}.tmp", Uuid::new_v4()));
        let result = (|| -> eyre::Result<()> {
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&temporary)?;
            file.write_all(encoded.as_bytes())?;
            file.sync_all()?;
            drop(file);
            replace_file(&temporary, &destination).map_err(Into::into)
        })();
        let _ = fs::remove_file(&temporary);
        result?;
        Ok(true)
    }

    /// Remove `signing-profile.json` from `home`, returning whether a file was deleted.
    ///
    /// # Errors
    /// Returns filesystem errors other than `NotFound`.
    pub fn remove(home: &AppHome) -> eyre::Result<bool> {
        let path = home.file_path(SIGNING_PROFILE_FILE_NAME);
        match fs::remove_file(&path) {
            Ok(()) => Ok(true),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
            Err(error) => Err(error.into()),
        }
    }
}

fn op_vault_and_item_prefix(reference: &str) -> Option<(&str, &str)> {
    let rest = reference.strip_prefix("op://")?;
    let mut parts = rest.splitn(3, '/');
    let vault = parts.next()?;
    let item = parts.next()?;
    (!vault.is_empty() && !item.is_empty()).then_some((vault, item))
}

fn same_op_vault_and_item(left: &str, right: &str) -> bool {
    op_vault_and_item_prefix(left).is_some_and(|pair| Some(pair) == op_vault_and_item_prefix(right))
}

fn validate_op_ref(reference: &str) -> eyre::Result<()> {
    eyre::ensure!(
        !reference.is_empty()
            && reference.len() <= 1024
            && !reference.chars().any(char::is_control)
            && reference.starts_with("op://"),
        "signing profile reference must start with op://"
    );
    let segments: Vec<&str> = reference[5..].split('/').collect();
    eyre::ensure!(
        segments.len() >= 3 && segments.iter().all(|seg| !seg.is_empty()),
        "signing profile reference must use op://YourVault/item/field syntax"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::env;

    #[test]
    fn roundtrips_valid_profile_and_rejects_invalid_fields() {
        let home = AppHome(env::temp_dir().join(format!("teamy-sign-prof-{}", Uuid::new_v4())));
        assert_eq!(SigningProfile::load_optional(&home).unwrap(), None);

        let profile = SigningProfile {
            account: Some("synthetic-account".into()),
            service_update_pfx_ref: Some("op://Synthetic/ServiceUpdate/pfx_base64".into()),
            service_update_passphrase_ref: Some(
                "op://Synthetic/ServiceUpdate/pfx_passphrase".into(),
            ),
            service_update_thumbprint_sha256: Some("A".repeat(64)),
            service_update_label: Some("teamy-software / Teamy Service Update Signing".into()),
            app_signing_pfx_ref: Some("op://Synthetic/AppSigning/pfx_base64".into()),
            app_signing_passphrase_ref: Some("op://Synthetic/AppSigning/pfx_passphrase".into()),
            app_signing_thumbprint_sha256: Some("B".repeat(64)),
            app_signing_label: Some("teamy-software / Teamy App & Script Signing".into()),
            timestamp_url: Some("https://timestamp.example.invalid/rfc3161".into()),
            signtool_path: Some(r"C:\Program Files (x86)\Windows Kits\10\bin\signtool.exe".into()),
            android_signing_keystore_ref: Some(
                "op://Synthetic/AndroidSigning/keystore_base64".into(),
            ),
            android_signing_passphrase_ref: Some(
                "op://Synthetic/AndroidSigning/keystore_passphrase".into(),
            ),
            android_signing_alias: Some("teamy-broker-release".into()),
            android_signing_cert_sha256: Some("C".repeat(64)),
            android_signing_label: Some(
                "teamy-software / Teamy Broker Android Release Signing".into(),
            ),
            android_sdk_root: Some(r"C:\Tools\Android\Sdk".into()),
            java_bin: Some(r"C:\Tools\Jdk\bin".into()),
            root_ca_pfx_ref: Some("op://Synthetic/RootCA/pfx_base64".into()),
            root_ca_passphrase_ref: Some("op://Synthetic/RootCA/pfx_passphrase".into()),
            root_ca_thumbprint_sha256: Some("D".repeat(64)),
            root_ca_label: Some("teamy-software / TeamDman Local Root CA".into()),
        };

        assert!(profile.save(&home).unwrap());
        assert!(!profile.save(&home).unwrap());
        assert_eq!(
            SigningProfile::load_optional(&home).unwrap(),
            Some(profile.clone())
        );
        assert_eq!(
            profile.label_for_reference("op://Synthetic/ServiceUpdate/pfx_base64"),
            Some("teamy-software / Teamy Service Update Signing")
        );
        assert_eq!(
            profile.label_for_reference("op://Synthetic/AppSigning/pfx_base64"),
            Some("teamy-software / Teamy App & Script Signing")
        );
        assert_eq!(
            profile.label_for_reference("op://Synthetic/AndroidSigning/keystore_base64"),
            Some("teamy-software / Teamy Broker Android Release Signing")
        );
        assert_eq!(
            profile.label_for_reference("op://Synthetic/RootCA/pfx_base64"),
            Some("teamy-software / TeamDman Local Root CA")
        );
        assert_eq!(
            profile.label_for_reference("op://Synthetic/Other/token"),
            None
        );

        // Existing v1 profiles without Android, Root CA, or display-label fields still deserialize cleanly.
        let legacy_v1 = r#"{"schema_version":1,"account":"synthetic-account","app_signing_pfx_ref":"op://Synthetic/AppSigning/pfx_base64"}"#;
        let parsed_legacy = SigningProfile::parse_json(legacy_v1).unwrap();
        assert_eq!(parsed_legacy.account.as_deref(), Some("synthetic-account"));
        assert_eq!(parsed_legacy.android_signing_keystore_ref, None);
        assert_eq!(parsed_legacy.android_signing_alias, None);
        assert_eq!(parsed_legacy.service_update_label, None);
        assert_eq!(parsed_legacy.app_signing_label, None);
        assert_eq!(parsed_legacy.android_signing_label, None);
        assert_eq!(parsed_legacy.root_ca_pfx_ref, None);
        assert_eq!(parsed_legacy.root_ca_passphrase_ref, None);
        assert_eq!(parsed_legacy.root_ca_thumbprint_sha256, None);
        assert_eq!(parsed_legacy.root_ca_label, None);

        let (t1_pfx, t1_pass) = profile.refs_for_tier(SensitivityTier::PrivilegedServiceUpdate);
        assert_eq!(t1_pfx, Some("op://Synthetic/ServiceUpdate/pfx_base64"));
        assert_eq!(t1_pass, Some("op://Synthetic/ServiceUpdate/pfx_passphrase"));
        let (ca_pfx, ca_pass) = profile.refs_for_tier(SensitivityTier::LocalTlsCertificate);
        assert_eq!(ca_pfx, Some("op://Synthetic/RootCA/pfx_base64"));
        assert_eq!(ca_pass, Some("op://Synthetic/RootCA/pfx_passphrase"));

        assert!(SigningProfile::remove(&home).unwrap());
        assert!(!SigningProfile::remove(&home).unwrap());
        fs::remove_dir(&home.0).unwrap();
    }

    #[test]
    fn rejects_invalid_signing_profile_json_fields() {
        for invalid in [
            "{}",
            r#"{"schema_version":2}"#,
            r#"{"schema_version":1,"unknown_key":"x"}"#,
            r#"{"schema_version":1,"account":"-bad"}"#,
            r#"{"schema_version":1,"service_update_pfx_ref":"not-op"}"#,
            r#"{"schema_version":1,"service_update_thumbprint_sha256":"short"}"#,
            r#"{"schema_version":1,"timestamp_url":"http://insecure.example.invalid"}"#,
            r#"{"schema_version":1,"signtool_path":"relative\\signtool.exe"}"#,
            r#"{"schema_version":1,"android_signing_keystore_ref":"not-op"}"#,
            r#"{"schema_version":1,"android_signing_passphrase_ref":"op://Synthetic/only_two"}"#,
            r#"{"schema_version":1,"android_signing_alias":"-bad-alias"}"#,
            r#"{"schema_version":1,"android_signing_cert_sha256":"short"}"#,
            r#"{"schema_version":1,"android_sdk_root":"relative\\sdk"}"#,
            r#"{"schema_version":1,"java_bin":"relative\\bin"}"#,
            r#"{"schema_version":1,"root_ca_pfx_ref":"not-op"}"#,
            r#"{"schema_version":1,"root_ca_passphrase_ref":"op://Synthetic/only_two"}"#,
            r#"{"schema_version":1,"root_ca_thumbprint_sha256":"short"}"#,
            r#"{"schema_version":1,"root_ca_label":"   "}"#,
        ] {
            let _ = SigningProfile::parse_json(invalid).unwrap_err();
        }
    }
}
