use super::AcquireRequest;
use super::Backend;
use super::SensitivityTier;
use facet::Facet;
use std::fmt;
use std::path::Path;

const SUPPORTED_AUTHENTICODE_EXTENSIONS: &[&str] =
    &["exe", "dll", "ps1", "psm1", "psd1", "cat", "msi", "msix"];

/// Request for broker-internal Authenticode or Android APK signing of a local artifact.
///
/// Raw private key bytes never cross the IPC pipe; the broker resolves the referenced
/// PFX/PKCS#12 keystore and passphrase internally, verifies `expected_sha256`, signs the file,
/// shreds ephemeral key buffers, and returns only non-secret signature verification metadata.
#[derive(Facet, Clone, PartialEq, Eq)]
pub struct SignArtifactRequest {
    pub account: String,
    pub pfx_secret_ref: String,
    pub passphrase_secret_ref: String,
    pub tier: SensitivityTier,
    pub artifact_path: String,
    pub expected_sha256: String,
    pub target_app: String,
    pub purpose: String,
    pub requesting_app: String,
    #[facet(default, skip_serializing_if = Option::is_none)]
    pub timestamp_url: Option<String>,
    #[facet(default, skip_serializing_if = Option::is_none)]
    pub apk_signing_alias: Option<String>,
    #[facet(default, skip_serializing_if = Option::is_none)]
    pub apk_expected_signer_sha256: Option<String>,
    #[facet(default, skip_serializing_if = Option::is_none)]
    pub apk_output_path: Option<String>,
}

impl fmt::Debug for SignArtifactRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SignArtifactRequest([redacted])")
    }
}

impl SignArtifactRequest {
    /// Returns `true` when this request targets an Android `.apk` artifact.
    #[must_use]
    pub fn is_apk(&self) -> bool {
        Path::new(&self.artifact_path)
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("apk"))
    }

    /// Validate every wire boundary invariant before approval or filesystem access.
    ///
    /// # Errors
    /// Rejects `StandardSecret`, invalid `op://` references, relative paths, unsupported extensions,
    /// malformed SHA-256 digests, control characters, non-HTTPS timestamp URLs, or invalid APK fields.
    pub fn validate(&self) -> eyre::Result<()> {
        eyre::ensure!(
            matches!(
                self.tier,
                SensitivityTier::AppCodeSigning | SensitivityTier::PrivilegedServiceUpdate
            ),
            "signing requests require app-code-signing or privileged-service-update tier"
        );
        for field in [
            &self.account,
            &self.pfx_secret_ref,
            &self.passphrase_secret_ref,
            &self.artifact_path,
            &self.purpose,
        ] {
            eyre::ensure!(
                !field.is_empty() && field.len() <= 1024 && !field.chars().any(char::is_control),
                "invalid signing request metadata"
            );
        }
        for short_field in [&self.target_app, &self.requesting_app] {
            eyre::ensure!(
                !short_field.is_empty()
                    && short_field.len() <= 256
                    && !short_field.chars().any(char::is_control),
                "invalid signing request metadata"
            );
        }
        eyre::ensure!(
            !self.account.starts_with('-'),
            "explicit account identifier required"
        );
        validate_secret_ref(&self.pfx_secret_ref)?;
        validate_secret_ref(&self.passphrase_secret_ref)?;

        let path = Path::new(&self.artifact_path);
        eyre::ensure!(path.is_absolute(), "artifact path must be absolute");
        let extension = path
            .extension()
            .and_then(|ext| ext.to_str())
            .map(str::to_ascii_lowercase);
        let is_apk = extension.as_deref() == Some("apk");
        eyre::ensure!(
            is_apk
                || extension
                    .as_deref()
                    .is_some_and(|ext| SUPPORTED_AUTHENTICODE_EXTENSIONS.contains(&ext)),
            "unsupported signing artifact extension"
        );

        eyre::ensure!(
            self.expected_sha256.len() == 64
                && self.expected_sha256.bytes().all(|b| b.is_ascii_hexdigit()),
            "expected SHA-256 must be 64 hexadecimal characters"
        );

        if is_apk {
            self.validate_apk_fields()?;
        } else {
            self.validate_authenticode_fields()?;
        }
        Ok(())
    }

    fn validate_apk_fields(&self) -> eyre::Result<()> {
        eyre::ensure!(
            self.tier == SensitivityTier::AppCodeSigning,
            "Android APK signing requires app-code-signing tier"
        );
        eyre::ensure!(
            self.timestamp_url.is_none(),
            "timestamp_url is not supported for Android APK signing"
        );
        let alias = self
            .apk_signing_alias
            .as_deref()
            .ok_or_else(|| eyre::eyre!("Android APK signing requires apk_signing_alias"))?;
        eyre::ensure!(
            !alias.is_empty()
                && alias.len() <= 256
                && !alias.chars().any(char::is_control)
                && !alias.starts_with('-'),
            "invalid Android APK signing alias"
        );
        let expected_cert = self.apk_expected_signer_sha256.as_deref().ok_or_else(|| {
            eyre::eyre!("Android APK signing requires apk_expected_signer_sha256")
        })?;
        eyre::ensure!(
            expected_cert.len() == 64 && expected_cert.bytes().all(|b| b.is_ascii_hexdigit()),
            "Android APK expected signer SHA-256 must be 64 hexadecimal characters"
        );
        if let Some(output) = &self.apk_output_path {
            eyre::ensure!(
                !output.is_empty() && output.len() <= 1024 && !output.chars().any(char::is_control),
                "invalid Android APK output path"
            );
            let out_path = Path::new(output);
            eyre::ensure!(
                out_path.is_absolute()
                    && out_path
                        .extension()
                        .and_then(|ext| ext.to_str())
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("apk")),
                "Android APK output path must be an absolute .apk path"
            );
        }
        Ok(())
    }

    fn validate_authenticode_fields(&self) -> eyre::Result<()> {
        eyre::ensure!(
            self.apk_signing_alias.is_none()
                && self.apk_expected_signer_sha256.is_none()
                && self.apk_output_path.is_none(),
            "APK signing fields are only permitted for .apk artifacts"
        );
        if let Some(url) = &self.timestamp_url {
            eyre::ensure!(
                !url.is_empty()
                    && url.len() <= 1024
                    && !url.chars().any(char::is_control)
                    && url.starts_with("https://"),
                "timestamp URL must use https://"
            );
        }
        Ok(())
    }

    /// Canonical non-secret grant scope stored in `GrantStore` for bounded signing iteration grants.
    #[must_use]
    pub fn signing_scope_request(&self) -> AcquireRequest {
        AcquireRequest {
            account: self.account.clone(),
            secret_ref: self.pfx_secret_ref.clone(),
            purpose: self.purpose.clone(),
            requesting_app: self.requesting_app.clone(),
            destination: format!("sign:{}:{}", self.tier.as_str(), self.target_app),
            backend: Backend::Memory,
        }
    }

    /// Upstream read request for the base64-encoded PFX material.
    #[must_use]
    pub fn pfx_acquire_request(&self) -> AcquireRequest {
        self.signing_scope_request()
    }

    /// Upstream read request for the PFX passphrase.
    #[must_use]
    pub fn passphrase_acquire_request(&self) -> AcquireRequest {
        AcquireRequest {
            account: self.account.clone(),
            secret_ref: self.passphrase_secret_ref.clone(),
            purpose: self.purpose.clone(),
            requesting_app: self.requesting_app.clone(),
            destination: format!("sign:{}:{}", self.tier.as_str(), self.target_app),
            backend: Backend::Memory,
        }
    }
}

fn validate_secret_ref(reference: &str) -> eyre::Result<()> {
    eyre::ensure!(
        reference.starts_with("op://"),
        "secret reference must start with op://"
    );
    let segments: Vec<&str> = reference[5..].split('/').collect();
    eyre::ensure!(
        segments.len() >= 3 && segments.iter().all(|seg| !seg.is_empty()),
        "explicit op://YourVault/item/field reference required"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn valid_request() -> SignArtifactRequest {
        SignArtifactRequest {
            account: "synthetic-account".into(),
            pfx_secret_ref: "op://Synthetic/ServiceSigning/pfx_base64".into(),
            passphrase_secret_ref: "op://Synthetic/ServiceSigning/pfx_passphrase".into(),
            tier: SensitivityTier::PrivilegedServiceUpdate,
            artifact_path: r"C:\Temp\synthetic-daemon.exe".into(),
            expected_sha256: "a".repeat(64),
            target_app: "teamy-mft-daemon".into(),
            purpose: "Sign synthetic daemon build".into(),
            requesting_app: "teamy-broker-cli".into(),
            timestamp_url: Some("https://timestamp.example.invalid/rfc3161".into()),
            apk_signing_alias: None,
            apk_expected_signer_sha256: None,
            apk_output_path: None,
        }
    }

    fn valid_apk_request() -> SignArtifactRequest {
        SignArtifactRequest {
            account: "synthetic-account".into(),
            pfx_secret_ref: "op://Synthetic/AndroidSigning/keystore_base64".into(),
            passphrase_secret_ref: "op://Synthetic/AndroidSigning/keystore_passphrase".into(),
            tier: SensitivityTier::AppCodeSigning,
            artifact_path: r"C:\Temp\aligned.apk".into(),
            expected_sha256: "b".repeat(64),
            target_app: "teamy-broker-android".into(),
            purpose: "Sign synthetic release APK".into(),
            requesting_app: "teamy-broker-cli".into(),
            timestamp_url: None,
            apk_signing_alias: Some("teamy-broker-release".into()),
            apk_expected_signer_sha256: Some("c".repeat(64)),
            apk_output_path: Some(r"C:\Temp\release.apk".into()),
        }
    }

    #[test]
    fn accepts_valid_signing_requests_and_supported_extensions() {
        for ext in SUPPORTED_AUTHENTICODE_EXTENSIONS {
            let mut req = valid_request();
            req.artifact_path = format!(r"C:\Temp\artifact.{}", ext.to_ascii_uppercase());
            req.validate().unwrap();
            assert!(!req.is_apk());
        }
        let apk = valid_apk_request();
        apk.validate().unwrap();
        assert!(apk.is_apk());
        assert_eq!(
            apk.signing_scope_request().destination,
            "sign:app-code-signing:teamy-broker-android"
        );

        let req = valid_request();
        let scope = req.signing_scope_request();
        scope.validate().unwrap();
        assert_eq!(
            scope.destination,
            "sign:privileged-service-update:teamy-mft-daemon"
        );
        assert_eq!(scope.backend, Backend::Memory);
        assert!(!format!("{req:?}").contains("synthetic-account"));
        assert!(!format!("{req:?}").contains("ServiceSigning"));
    }

    #[test]
    fn rejects_invalid_apk_fields_and_tier_combinations() {
        let mut wrong_tier = valid_apk_request();
        wrong_tier.tier = SensitivityTier::PrivilegedServiceUpdate;
        drop(wrong_tier.validate().unwrap_err());

        let mut missing_alias = valid_apk_request();
        missing_alias.apk_signing_alias = None;
        drop(missing_alias.validate().unwrap_err());

        let mut dash_alias = valid_apk_request();
        dash_alias.apk_signing_alias = Some("--bad".into());
        drop(dash_alias.validate().unwrap_err());

        let mut missing_sha = valid_apk_request();
        missing_sha.apk_expected_signer_sha256 = None;
        drop(missing_sha.validate().unwrap_err());

        let mut bad_out = valid_apk_request();
        bad_out.apk_output_path = Some(r"relative\out.apk".into());
        drop(bad_out.validate().unwrap_err());

        let mut bad_out_ext = valid_apk_request();
        bad_out_ext.apk_output_path = Some(r"C:\Temp\out.exe".into());
        drop(bad_out_ext.validate().unwrap_err());

        let mut exe_with_apk_field = valid_request();
        exe_with_apk_field.apk_signing_alias = Some("alias".into());
        drop(exe_with_apk_field.validate().unwrap_err());
    }

    #[test]
    fn rejects_standard_tier_relative_paths_bad_extensions_hashes_refs_and_http_timestamps() {
        let mut standard = valid_request();
        standard.tier = SensitivityTier::StandardSecret;
        let _ = standard.validate().unwrap_err();

        let mut relative = valid_request();
        relative.artifact_path = r"relative\artifact.exe".into();
        let _ = relative.validate().unwrap_err();

        let mut bad_ext = valid_request();
        bad_ext.artifact_path = r"C:\Temp\artifact.txt".into();
        let _ = bad_ext.validate().unwrap_err();

        let mut short_hash = valid_request();
        short_hash.expected_sha256 = "abcd".into();
        let _ = short_hash.validate().unwrap_err();

        let mut non_hex = valid_request();
        non_hex.expected_sha256 = "z".repeat(64);
        let _ = non_hex.validate().unwrap_err();

        let mut bad_ref = valid_request();
        bad_ref.pfx_secret_ref = "https://not-op".into();
        let _ = bad_ref.validate().unwrap_err();

        let mut http_ts = valid_request();
        http_ts.timestamp_url = Some("http://insecure.example.invalid".into());
        let _ = http_ts.validate().unwrap_err();

        let mut dash_account = valid_request();
        dash_account.account = "--flag".into();
        let _ = dash_account.validate().unwrap_err();
    }
}
