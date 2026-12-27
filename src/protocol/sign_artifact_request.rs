use super::AcquireRequest;
use super::Backend;
use super::SensitivityTier;
use facet::Facet;
use std::fmt;
use std::path::Path;

const SUPPORTED_ARTIFACT_EXTENSIONS: &[&str] =
    &["exe", "dll", "ps1", "psm1", "psd1", "cat", "msi", "msix"];

/// Request for broker-internal Authenticode signing of a local artifact.
///
/// Raw private key bytes never cross the IPC pipe; the broker resolves the referenced
/// PFX and passphrase internally, verifies `expected_sha256`, signs the file, shreds
/// ephemeral key buffers, and returns only non-secret signature verification metadata.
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
}

impl fmt::Debug for SignArtifactRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SignArtifactRequest([redacted])")
    }
}

impl SignArtifactRequest {
    /// Validate every wire boundary invariant before approval or filesystem access.
    ///
    /// # Errors
    /// Rejects `StandardSecret`, invalid `op://` references, relative paths, unsupported extensions,
    /// malformed SHA-256 digests, control characters, or non-HTTPS timestamp URLs.
    pub fn validate(&self) -> eyre::Result<()> {
        eyre::ensure!(
            self.tier.is_signing(),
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
        eyre::ensure!(
            extension
                .as_deref()
                .is_some_and(|ext| SUPPORTED_ARTIFACT_EXTENSIONS.contains(&ext)),
            "unsupported signing artifact extension"
        );

        eyre::ensure!(
            self.expected_sha256.len() == 64
                && self.expected_sha256.bytes().all(|b| b.is_ascii_hexdigit()),
            "expected SHA-256 must be 64 hexadecimal characters"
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
        }
    }

    #[test]
    fn accepts_valid_signing_requests_and_supported_extensions() {
        for ext in SUPPORTED_ARTIFACT_EXTENSIONS {
            let mut req = valid_request();
            req.artifact_path = format!(r"C:\Temp\artifact.{}", ext.to_ascii_uppercase());
            req.validate().unwrap();
        }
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
