use super::SensitivityTier;
use super::SignArtifactRequest;
use facet::Facet;
use std::fmt;
use std::path::Path;

/// Non-secret metadata sent over the enrolled TLS 1.3 phone channel for `sign-artifact-v1`.
///
/// Raw private keys and passphrases never appear in this JSON metadata; phone-supplied
/// passphrases and optional encrypted PFX blobs travel only in separate bounded binary frames.
#[derive(Clone, Facet, PartialEq, Eq)]
pub struct SigningContext {
    pub tier: SensitivityTier,
    pub target_app: String,
    pub artifact_name: String,
    pub artifact_path: String,
    pub expected_sha256: String,
    pub requesting_app: String,
    pub purpose: String,
    pub account: String,
    pub pfx_secret_ref: String,
    pub passphrase_secret_ref: String,
    pub connected_process_id: u32,
    pub pfx_cached: bool,
    pub is_apk: bool,
    #[facet(default, skip_serializing_if = Option::is_none)]
    pub apk_signing_alias: Option<String>,
    #[facet(default, skip_serializing_if = Option::is_none)]
    pub apk_expected_signer_sha256: Option<String>,
    #[facet(default, skip_serializing_if = Option::is_none)]
    pub display_label: Option<String>,
    #[facet(default, skip_serializing_if = Option::is_none)]
    pub caller_chain: Option<String>,
    #[facet(default, skip_serializing_if = Option::is_none)]
    pub max_grant_duration_seconds: Option<u64>,
}

impl fmt::Debug for SigningContext {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SigningContext([metadata redacted])")
    }
}

impl SigningContext {
    /// Build a validated phone-wire signing context from an already-validated [`SignArtifactRequest`].
    ///
    /// # Errors
    /// Rejects invalid signing request fields.
    pub fn from_request(
        request: &SignArtifactRequest,
        connected_process_id: u32,
        pfx_cached: bool,
        display_label: Option<String>,
        caller_chain: Option<String>,
        max_grant_duration_seconds: Option<u64>,
    ) -> eyre::Result<Self> {
        request.validate()?;
        let artifact_name = Path::new(&request.artifact_path)
            .file_name()
            .and_then(|name| name.to_str())
            .filter(|name| !name.is_empty() && !name.chars().any(char::is_control))
            .unwrap_or(&request.artifact_path)
            .to_owned();
        Ok(Self {
            tier: request.tier,
            target_app: request.target_app.clone(),
            artifact_name,
            artifact_path: request.artifact_path.clone(),
            expected_sha256: request.expected_sha256.to_ascii_uppercase(),
            requesting_app: request.requesting_app.clone(),
            purpose: request.purpose.clone(),
            account: request.account.clone(),
            pfx_secret_ref: request.pfx_secret_ref.clone(),
            passphrase_secret_ref: request.passphrase_secret_ref.clone(),
            connected_process_id,
            pfx_cached,
            is_apk: request.is_apk(),
            apk_signing_alias: request.apk_signing_alias.clone(),
            apk_expected_signer_sha256: request
                .apk_expected_signer_sha256
                .as_ref()
                .map(|sha| sha.to_ascii_uppercase()),
            display_label,
            caller_chain,
            max_grant_duration_seconds,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_redacted_context_with_basename_and_uppercased_digests() {
        let request = SignArtifactRequest {
            account: "synthetic-account".into(),
            pfx_secret_ref: "op://Synthetic/AndroidSigning/keystore_base64".into(),
            passphrase_secret_ref: "op://Synthetic/AndroidSigning/keystore_passphrase".into(),
            tier: SensitivityTier::AppCodeSigning,
            artifact_path: r"C:\Temp\release-unsigned-aligned.apk".into(),
            expected_sha256: "a".repeat(64),
            target_app: "teamy-broker-android".into(),
            purpose: "Sign synthetic release APK".into(),
            requesting_app: "teamy-broker-cli".into(),
            timestamp_url: None,
            apk_signing_alias: Some("teamy-broker-release".into()),
            apk_expected_signer_sha256: Some("b".repeat(64)),
            apk_output_path: Some(r"C:\Temp\release.apk".into()),
        };
        let context = SigningContext::from_request(
            &request,
            4242,
            true,
            Some("teamy-software / Teamy Broker Android Release Signing".into()),
            Some("pwsh.exe \u{203a} teamy-broker.exe (PID 4242)".into()),
            Some(14_400),
        )
        .unwrap();
        assert_eq!(context.artifact_name, "release-unsigned-aligned.apk");
        assert_eq!(context.expected_sha256, "A".repeat(64));
        assert_eq!(
            context.apk_expected_signer_sha256.as_deref(),
            Some("B".repeat(64).as_str())
        );
        assert!(context.is_apk);
        assert!(context.pfx_cached);
        assert!(!format!("{context:?}").contains("synthetic-account"));
        let json = facet_json::to_string(&context).unwrap();
        let decoded: SigningContext = facet_json::from_str(&json).unwrap();
        assert_eq!(decoded, context);
    }
}
