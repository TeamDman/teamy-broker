use crate::broker::app_request::AppRequest;
use crate::broker::sign_apk_command_request::SignApkCommandRequest;
use crate::paths::AppHome;
use arbitrary::Arbitrary;
use facet::Facet;
use figue as args;
use std::env;
use std::path::PathBuf;

const DEFAULT_REQUESTING_APP: &str = "teamy-broker-cli";

#[derive(Facet, Arbitrary, Debug, PartialEq)]
#[facet(rename_all = "kebab-case")]
pub struct SignApkArgs {
    /// Path to the unsigned, zipaligned local `.apk` to sign inside the broker.
    #[facet(args::positional)]
    pub artifact_path: String,
    /// Optional output `.apk` path; when omitted, replaces the input `.apk` atomically in place.
    #[facet(args::named)]
    pub out: Option<String>,
    /// Target Android application identity covered by this Tier 2 signing request.
    #[facet(args::named)]
    pub target_app: String,
    /// Operator-visible reason for signing this APK.
    #[facet(args::named)]
    pub purpose: String,
    /// Claimed requesting application label (defaults to `teamy-broker-cli`).
    #[facet(args::named)]
    pub requesting_app: Option<String>,
    /// Explicit 1Password account identifier; defaults to `signing-profile.json`.
    #[facet(args::named)]
    pub account: Option<String>,
    /// Explicit `op://...` reference for the base64-encoded PKCS#12 keystore; defaults to `signing-profile.json`.
    #[facet(args::named)]
    pub keystore_ref: Option<String>,
    /// Explicit `op://...` reference for the keystore passphrase; defaults to `signing-profile.json`.
    #[facet(args::named)]
    pub passphrase_ref: Option<String>,
    /// Explicit keystore entry alias; defaults to `signing-profile.json`'s `android_signing_alias`.
    #[facet(args::named)]
    pub alias: Option<String>,
    /// Explicit 64-hex expected signer certificate SHA-256; defaults to `signing-profile.json`'s `android_signing_cert_sha256`.
    #[facet(args::named)]
    pub expected_signer_sha256: Option<String>,
    /// Explicit absolute configuration directory for resolving `signing-profile.json`.
    #[facet(args::named)]
    pub app_home: Option<String>,
}

impl SignApkArgs {
    /// Validate CLI arguments and build a typed [`AppRequest::SignApk`] without contacting the broker.
    ///
    /// # Errors
    /// Rejects non-`.apk` paths, malformed fields, invalid SHA-256 overrides, or relative `--app-home`.
    pub fn into_request(self) -> eyre::Result<AppRequest> {
        let artifact_path = resolve_cli_path(&self.artifact_path, "APK artifact path")?;
        eyre::ensure!(
            artifact_path
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("apk")),
            "APK artifact path must end with .apk"
        );
        let output_path = self
            .out
            .map(|raw| {
                let path = resolve_cli_path(&raw, "APK output path")?;
                eyre::ensure!(
                    path.extension()
                        .and_then(|ext| ext.to_str())
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("apk")),
                    "APK output path must end with .apk"
                );
                Ok(path)
            })
            .transpose()?;
        eyre::ensure!(
            !self.target_app.is_empty()
                && self.target_app.len() <= 256
                && !self.target_app.chars().any(char::is_control),
            "target-app is invalid"
        );
        eyre::ensure!(
            !self.purpose.is_empty()
                && self.purpose.len() <= 1024
                && !self.purpose.chars().any(char::is_control),
            "purpose is invalid"
        );
        let requesting_app = self
            .requesting_app
            .unwrap_or_else(|| DEFAULT_REQUESTING_APP.to_owned());
        eyre::ensure!(
            !requesting_app.is_empty()
                && requesting_app.len() <= 256
                && !requesting_app.chars().any(char::is_control),
            "requesting-app is invalid"
        );
        if let Some(alias) = &self.alias {
            eyre::ensure!(
                !alias.is_empty()
                    && alias.len() <= 256
                    && !alias.chars().any(char::is_control)
                    && !alias.starts_with('-'),
                "signing alias is invalid"
            );
        }
        if let Some(sha) = &self.expected_signer_sha256 {
            eyre::ensure!(
                sha.len() == 64 && sha.bytes().all(|b| b.is_ascii_hexdigit()),
                "expected-signer-sha256 must be 64 hexadecimal characters"
            );
        }
        let app_home = self
            .app_home
            .map(|raw| {
                let path = PathBuf::from(raw);
                eyre::ensure!(
                    path.is_absolute(),
                    "application home must be an absolute path"
                );
                Ok(AppHome(path))
            })
            .transpose()?;

        Ok(AppRequest::SignApk(Box::new(SignApkCommandRequest {
            artifact_path,
            output_path,
            target_app: self.target_app,
            purpose: self.purpose,
            requesting_app,
            account: self.account,
            keystore_secret_ref: self.keystore_ref,
            passphrase_secret_ref: self.passphrase_ref,
            alias: self.alias,
            expected_signer_sha256: self.expected_signer_sha256,
            app_home,
        })))
    }
}

fn resolve_cli_path(raw: &str, label: &str) -> eyre::Result<PathBuf> {
    eyre::ensure!(
        !raw.is_empty() && raw.len() <= 1024 && !raw.chars().any(char::is_control),
        "{label} is invalid"
    );
    let path = PathBuf::from(raw);
    if path.is_absolute() {
        Ok(path)
    } else {
        Ok(env::current_dir()?.join(path))
    }
}
