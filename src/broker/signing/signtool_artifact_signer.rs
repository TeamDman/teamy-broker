use super::ApkSignerArtifactSigner;
use super::ArtifactSigner;
use super::PrivateTempPfx;
use super::SignedArtifactOutput;
use super::SignerCertificateInfo;
use super::artifact_integrity::assert_expected_sha256;
use super::artifact_integrity::verify_regular_file_and_hash;
use super::base64_decode::decode_pfx_base64;
use super::signtool_locator::locate_signtool;
use crate::broker::signing_profile::SigningProfile;
use crate::paths::AppHome;
use crate::protocol::SignArtifactRequest;
use std::path::Path;
use std::path::PathBuf;
use std::pin::Pin;
use std::process::Stdio;
use std::str;
use std::time::Duration;
use tokio::process::Command;
use tokio::time;
use zeroize::Zeroizing;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const SIGNTOOL_TIMEOUT: Duration = Duration::from_secs(60);

/// Production broker-side Authenticode signer invoking Windows SDK `signtool.exe` directly.
///
/// Decodes PFX material into a user-private DACL-protected temporary file shredded on drop,
/// never invokes a shell, and never logs command arguments or passphrases.
#[derive(Debug, Default, Clone)]
pub struct SignToolArtifactSigner {
    signtool_override: Option<PathBuf>,
    temp_root: Option<PathBuf>,
}

impl SignToolArtifactSigner {
    #[must_use]
    pub fn with_signtool_override(mut self, path: PathBuf) -> Self {
        self.signtool_override = Some(path);
        self
    }

    #[must_use]
    pub fn with_temp_root(mut self, dir: PathBuf) -> Self {
        self.temp_root = Some(dir);
        self
    }

    fn resolve_signtool(&self) -> eyre::Result<PathBuf> {
        if let Some(path) = &self.signtool_override {
            return locate_signtool(Some(path.as_path()));
        }
        let configured = AppHome::resolve()
            .ok()
            .and_then(|home| SigningProfile::load_optional(&home).ok().flatten())
            .and_then(|profile| profile.signtool_path)
            .map(PathBuf::from);
        locate_signtool(configured.as_deref())
    }
}

impl ArtifactSigner for SignToolArtifactSigner {
    fn sign<'a>(
        &'a self,
        request: &'a SignArtifactRequest,
        pfx_base64: &'a [u8],
        passphrase: &'a [u8],
    ) -> Pin<Box<dyn Future<Output = eyre::Result<SignedArtifactOutput>> + Send + 'a>> {
        Box::pin(async move {
            request.validate()?;
            if request.is_apk() {
                let mut apk_signer = ApkSignerArtifactSigner::default();
                if let Some(dir) = &self.temp_root {
                    apk_signer = apk_signer.with_temp_root(dir.clone());
                }
                return apk_signer.sign(request, pfx_base64, passphrase).await;
            }
            let artifact_path = Path::new(&request.artifact_path);
            let _verified_pre_hash =
                assert_expected_sha256(artifact_path, &request.expected_sha256)?;

            let pfx_bytes = decode_pfx_base64(pfx_base64)?;
            let raw_pass = str::from_utf8(passphrase)
                .map_err(|_redacted| eyre::eyre!("signing passphrase must be valid UTF-8"))?;
            let pass_trimmed = Zeroizing::new(raw_pass.trim_end_matches(['\r', '\n']).to_owned());
            eyre::ensure!(
                !pass_trimmed.is_empty() && !pass_trimmed.contains('\0'),
                "signing passphrase invalid"
            );

            let signtool = self.resolve_signtool()?;
            let temp_pfx = match &self.temp_root {
                Some(dir) => PrivateTempPfx::create_in(dir, &pfx_bytes)?,
                None => PrivateTempPfx::create_default(&pfx_bytes)?,
            };

            let mut command = Command::new(&signtool);
            command
                .arg("sign")
                .arg("/f")
                .arg(temp_pfx.path())
                .arg("/p")
                .arg(pass_trimmed.as_str())
                .arg("/fd")
                .arg("SHA256");
            if let Some(url) = &request.timestamp_url {
                command.arg("/tr").arg(url).arg("/td").arg("SHA256");
            }
            command
                .arg(artifact_path)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .kill_on_drop(true);
            #[cfg(windows)]
            command.creation_flags(CREATE_NO_WINDOW);

            let status = time::timeout(SIGNTOOL_TIMEOUT, command.status())
                .await
                .map_err(|_timeout| eyre::eyre!("artifact signing timed out"))?
                .map_err(|_io| eyre::eyre!("signtool invocation failed"))?;

            // Shred and remove temporary PFX before inspecting the signed artifact.
            drop(temp_pfx);
            drop(pass_trimmed);
            drop(pfx_bytes);

            eyre::ensure!(status.success(), "artifact signing failed");

            let signed_sha256 = verify_regular_file_and_hash(artifact_path)?;
            let cert = SignerCertificateInfo::inspect_file(artifact_path)?;

            Ok(SignedArtifactOutput {
                signed_sha256,
                signer_thumbprint_sha256: cert.thumbprint_sha256,
                signer_subject: cert.subject,
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::SensitivityTier;
    use std::env;
    use std::fs;
    use uuid::Uuid;

    #[tokio::test]
    async fn rejects_hash_mismatch_and_invalid_base64_before_invoking_signtool() {
        let root = env::temp_dir().join(format!("teamy-signtool-test-{}", Uuid::new_v4()));
        fs::create_dir_all(&root).unwrap();
        let artifact = root.join("candidate.exe");
        fs::write(&artifact, b"synthetic payload").unwrap();
        let actual = verify_regular_file_and_hash(&artifact).unwrap();

        let signer = SignToolArtifactSigner::default().with_temp_root(root.join("tmp-sign"));

        let wrong_hash = SignArtifactRequest {
            account: "synthetic-account".into(),
            pfx_secret_ref: "op://Synthetic/Signing/pfx_base64".into(),
            passphrase_secret_ref: "op://Synthetic/Signing/pfx_passphrase".into(),
            tier: SensitivityTier::AppCodeSigning,
            artifact_path: artifact.to_string_lossy().into_owned(),
            expected_sha256: "0".repeat(64),
            target_app: "synthetic-app".into(),
            purpose: "synthetic hash mismatch test".into(),
            requesting_app: "teamy-broker-test".into(),
            timestamp_url: None,
            apk_signing_alias: None,
            apk_expected_signer_sha256: None,
            apk_output_path: None,
        };
        let err = signer
            .sign(&wrong_hash, b"AQID", b"pass")
            .await
            .unwrap_err();
        assert!(err.to_string().contains("SHA-256 mismatch"), "{err}");

        let bad_b64 = SignArtifactRequest {
            expected_sha256: actual,
            ..wrong_hash
        };
        let err = signer
            .sign(&bad_b64, b"not-valid-base64!!!", b"pass")
            .await
            .unwrap_err();
        assert!(err.to_string().contains("base64"), "{err}");

        // Staging dir must not retain any temporary PFX files.
        assert!(!root.join("tmp-sign").exists());
        fs::remove_dir_all(&root).unwrap();
    }
}
