use super::sign_tier_arg::SignTierArg;
use crate::broker::app_request::AppRequest;
use crate::broker::sign_command_request::SignCommandRequest;
use crate::broker::sign_manifest_spec::SignManifestSpec;
use crate::paths::AppHome;
use arbitrary::Arbitrary;
use facet::Facet;
use figue as args;
use std::env;
use std::path::PathBuf;

const DEFAULT_REQUESTING_APP: &str = "teamy-broker-cli";

#[derive(Facet, Arbitrary, Debug, PartialEq)]
#[facet(rename_all = "kebab-case")]
pub struct SignArgs {
    /// Path to the local artifact to Authenticode-sign inside the broker.
    #[facet(args::positional)]
    pub artifact_path: String,
    /// Signing sensitivity tier (`app-code-signing` or `privileged-service-update`).
    #[facet(args::named)]
    pub tier: SignTierArg,
    /// Target application or service identity covered by this signing request.
    #[facet(args::named)]
    pub target_app: String,
    /// Operator-visible reason for signing this artifact.
    #[facet(args::named)]
    pub purpose: String,
    /// Claimed requesting application label (defaults to `teamy-broker-cli`).
    #[facet(args::named)]
    pub requesting_app: Option<String>,
    /// Explicit 1Password account identifier; defaults to `signing-profile.json`.
    #[facet(args::named)]
    pub account: Option<String>,
    /// Explicit `op://...` reference for the base64-encoded PFX; defaults to `signing-profile.json`.
    #[facet(args::named)]
    pub pfx_ref: Option<String>,
    /// Explicit `op://...` reference for the PFX passphrase; defaults to `signing-profile.json`.
    #[facet(args::named)]
    pub passphrase_ref: Option<String>,
    /// Optional RFC 3161 HTTPS timestamp server URL; defaults to `signing-profile.json`.
    #[facet(args::named)]
    pub timestamp_url: Option<String>,
    /// Explicit absolute configuration directory for resolving `signing-profile.json`.
    #[facet(args::named)]
    pub app_home: Option<String>,
    /// Optional Tier 1 output path for writing a `SignedUpdateManifest` JSON file after signing.
    #[facet(args::named)]
    pub manifest_out: Option<String>,
    /// Target Windows service name recorded in the Tier 1 manifest (defaults to `--target-app`).
    #[facet(args::named)]
    pub target_service: Option<String>,
    /// Application version string recorded in the Tier 1 manifest (required with `--manifest-out`).
    #[facet(args::named)]
    pub app_version: Option<String>,
    /// Git revision recorded in the Tier 1 manifest (required with `--manifest-out`).
    #[facet(args::named)]
    pub git_revision: Option<String>,
    /// Build timestamp in Unix milliseconds recorded in the Tier 1 manifest (defaults to current time).
    #[facet(args::named)]
    pub build_unix_ms: Option<u64>,
    /// Strictly monotonic update sequence number recorded in the Tier 1 manifest (required with `--manifest-out`).
    #[facet(args::named)]
    pub update_sequence: Option<u64>,
    /// Request a Phase 4 phone hardware ECDSA P-256 co-signature over the generated Tier 1 manifest.
    #[facet(args::named, default)]
    pub phone_cosign: bool,
    /// Optional output path to atomically write the raw Base64 phone co-signature (requires `--phone-cosign`).
    #[facet(args::named)]
    pub cosignature_out: Option<String>,
}

impl SignArgs {
    /// Validate CLI arguments and build a typed [`AppRequest::SignArtifact`] without contacting the broker.
    ///
    /// # Errors
    /// Rejects malformed paths, invalid manifest flag combinations, or invalid field values.
    pub fn into_request(self) -> eyre::Result<AppRequest> {
        let artifact_path = resolve_cli_path(&self.artifact_path, "artifact path")?;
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

        let manifest = build_manifest_spec(
            self.tier,
            &self.target_app,
            self.manifest_out,
            self.target_service,
            self.app_version,
            self.git_revision,
            self.build_unix_ms,
            self.update_sequence,
        )?;
        if self.cosignature_out.is_some() {
            eyre::ensure!(
                self.phone_cosign,
                "--cosignature-out requires --phone-cosign"
            );
        }
        if self.phone_cosign {
            eyre::ensure!(
                self.tier == SignTierArg::PrivilegedServiceUpdate && manifest.is_some(),
                "--phone-cosign requires --tier privileged-service-update and --manifest-out"
            );
        }
        let cosignature_out = self
            .cosignature_out
            .map(|raw| resolve_cli_path(&raw, "cosignature output path"))
            .transpose()?;

        Ok(AppRequest::SignArtifact(Box::new(SignCommandRequest {
            artifact_path,
            tier: self.tier.into_sensitivity_tier(),
            target_app: self.target_app,
            purpose: self.purpose,
            requesting_app,
            account: self.account,
            pfx_secret_ref: self.pfx_ref,
            passphrase_secret_ref: self.passphrase_ref,
            timestamp_url: self.timestamp_url,
            app_home,
            manifest,
            phone_cosign: self.phone_cosign,
            cosignature_out,
        })))
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "Validates the CLI manifest flag group directly without introducing a parameter bag"
)]
fn build_manifest_spec(
    tier: SignTierArg,
    target_app: &str,
    manifest_out: Option<String>,
    target_service: Option<String>,
    app_version: Option<String>,
    git_revision: Option<String>,
    build_unix_ms: Option<u64>,
    update_sequence: Option<u64>,
) -> eyre::Result<Option<SignManifestSpec>> {
    let Some(raw_manifest) = manifest_out else {
        eyre::ensure!(
            target_service.is_none()
                && app_version.is_none()
                && git_revision.is_none()
                && build_unix_ms.is_none()
                && update_sequence.is_none(),
            "manifest metadata flags require --manifest-out"
        );
        return Ok(None);
    };
    eyre::ensure!(
        tier == SignTierArg::PrivilegedServiceUpdate,
        "--manifest-out is only supported for --tier privileged-service-update"
    );
    let manifest_out = resolve_cli_path(&raw_manifest, "manifest output path")?;
    let target_service = target_service.unwrap_or_else(|| target_app.to_owned());
    let app_version = app_version
        .ok_or_else(|| eyre::eyre!("--app-version is required when --manifest-out is set"))?;
    let git_revision = git_revision
        .ok_or_else(|| eyre::eyre!("--git-revision is required when --manifest-out is set"))?;
    let update_sequence = update_sequence
        .ok_or_else(|| eyre::eyre!("--update-sequence is required when --manifest-out is set"))?;
    eyre::ensure!(
        update_sequence > 0,
        "--update-sequence must be greater than 0"
    );
    eyre::ensure!(
        build_unix_ms.is_none_or(|ts| ts > 0),
        "--build-unix-ms must be greater than 0"
    );
    for field in [&target_service, &app_version, &git_revision] {
        eyre::ensure!(
            !field.is_empty() && field.len() <= 256 && !field.chars().any(char::is_control),
            "manifest metadata field is invalid"
        );
    }
    Ok(Some(SignManifestSpec {
        manifest_out,
        target_service,
        app_version,
        git_revision,
        build_unix_ms,
        update_sequence,
    }))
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
