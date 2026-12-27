use crate::broker::app_request::AppRequest;
use crate::broker::phone_cosign_manifest_command_request::PhoneCosignManifestCommandRequest;
use arbitrary::Arbitrary;
use facet::Facet;
use figue as args;
use std::env;
use std::path::PathBuf;

#[derive(Facet, Arbitrary, Debug, PartialEq)]
#[facet(rename_all = "kebab-case")]
pub struct PhoneCosignManifestArgs {
    /// Path to the `SignedUpdateManifest` JSON file to co-sign on the paired phone.
    #[facet(args::named)]
    pub manifest: String,
    /// Optional path to atomically write the raw Base64 ECDSA P-256 co-signature.
    #[facet(args::named)]
    pub cosignature_out: Option<String>,
    /// Emit machine-readable JSON output (shorthand for `--output-format json`).
    #[facet(args::named, default)]
    pub json: bool,
}

impl PhoneCosignManifestArgs {
    /// Validate paths and build a typed [`AppRequest::PhoneCosignManifest`] without contacting the broker.
    ///
    /// # Errors
    /// Rejects empty, control-containing, or overlong manifest or cosignature output paths.
    pub fn into_request(self) -> eyre::Result<AppRequest> {
        let manifest_path = resolve_cli_path(&self.manifest, "manifest path")?;
        let cosignature_out = self
            .cosignature_out
            .map(|raw| resolve_cli_path(&raw, "cosignature output path"))
            .transpose()?;
        Ok(AppRequest::PhoneCosignManifest(
            PhoneCosignManifestCommandRequest {
                manifest_path,
                cosignature_out,
            },
        ))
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
