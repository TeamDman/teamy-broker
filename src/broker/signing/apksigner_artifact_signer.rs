use super::ArtifactSigner;
use super::PrivateTempPfx;
use super::SignedArtifactOutput;
use super::apk_signer_certificate::ApkSignerCertificate;
use super::apksigner_locator::ApkSignerTools;
use super::apksigner_locator::locate_apksigner;
use super::artifact_integrity::assert_expected_sha256;
use super::artifact_integrity::verify_no_reparse_points;
use super::artifact_integrity::verify_regular_file_and_hash;
use super::base64_decode::decode_pfx_base64;
use super::temp_output_guard::TempOutputGuard;
use crate::broker::signing_profile::SigningProfile;
use crate::paths::AppHome;
use crate::platform::atomic_file::replace_file;
use crate::protocol::SignArtifactRequest;
use std::path::Path;
use std::path::PathBuf;
use std::pin::Pin;
use std::process::Stdio;
use std::str;
use std::time::Duration;
use tokio::process::Command;
use tokio::time;
use uuid::Uuid;
use zeroize::Zeroizing;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const APKSIGNER_TIMEOUT: Duration = Duration::from_secs(60);
const KS_PASS_ENV: &str = "TEAMY_BROKER_APK_KS_PASS";
const KEY_PASS_ENV: &str = "TEAMY_BROKER_APK_KEY_PASS";

/// Production broker-side Android APK signer invoking `java.exe -jar apksigner.jar` directly.
///
/// Decodes base64 PKCS#12 keystore material into a user-private DACL-protected temporary `.p12`
/// shredded on drop, supplies passphrases solely via child-process environment variables
/// (`--ks-pass env:...` / `--key-pass env:...`), verifies the resulting signer certificate
/// SHA-256 via `apksigner verify --print-certs`, and atomically publishes the signed APK.
#[derive(Debug, Default, Clone)]
pub struct ApkSignerArtifactSigner {
    android_sdk_override: Option<PathBuf>,
    java_bin_override: Option<PathBuf>,
    temp_root: Option<PathBuf>,
}

impl ApkSignerArtifactSigner {
    #[must_use]
    pub fn with_android_sdk_override(mut self, path: PathBuf) -> Self {
        self.android_sdk_override = Some(path);
        self
    }

    #[must_use]
    pub fn with_java_bin_override(mut self, path: PathBuf) -> Self {
        self.java_bin_override = Some(path);
        self
    }

    #[must_use]
    pub fn with_temp_root(mut self, dir: PathBuf) -> Self {
        self.temp_root = Some(dir);
        self
    }

    fn resolve_tools(&self) -> eyre::Result<ApkSignerTools> {
        let profile = if self.android_sdk_override.is_none() || self.java_bin_override.is_none() {
            AppHome::resolve()
                .ok()
                .and_then(|home| SigningProfile::load_optional(&home).ok().flatten())
        } else {
            None
        };
        let sdk_override = self.android_sdk_override.clone().or_else(|| {
            profile
                .as_ref()
                .and_then(|loaded| loaded.android_sdk_root.as_deref())
                .map(PathBuf::from)
        });
        let java_override = self.java_bin_override.clone().or_else(|| {
            profile
                .as_ref()
                .and_then(|loaded| loaded.java_bin.as_deref())
                .map(PathBuf::from)
        });
        locate_apksigner(sdk_override.as_deref(), java_override.as_deref())
    }
}

impl ArtifactSigner for ApkSignerArtifactSigner {
    fn sign<'a>(
        &'a self,
        request: &'a SignArtifactRequest,
        pfx_base64: &'a [u8],
        passphrase: &'a [u8],
    ) -> Pin<Box<dyn Future<Output = eyre::Result<SignedArtifactOutput>> + Send + 'a>> {
        Box::pin(async move {
            request.validate()?;
            eyre::ensure!(request.is_apk(), "APK signer requires an .apk artifact");
            let alias = request
                .apk_signing_alias
                .as_deref()
                .ok_or_else(|| eyre::eyre!("APK signing alias required"))?;
            let expected_signer_sha256 = request
                .apk_expected_signer_sha256
                .as_deref()
                .ok_or_else(|| eyre::eyre!("expected APK signer SHA-256 required"))?;

            let input_path = Path::new(&request.artifact_path);
            let _verified_pre_hash = assert_expected_sha256(input_path, &request.expected_sha256)?;

            let destination_path = request
                .apk_output_path
                .as_deref()
                .map_or(input_path, Path::new);
            let destination_parent = destination_path
                .parent()
                .ok_or_else(|| eyre::eyre!("APK destination parent directory unavailable"))?;
            verify_no_reparse_points(destination_parent)?;
            if destination_path.exists() {
                verify_no_reparse_points(destination_path)?;
            }

            let p12_bytes = decode_pfx_base64(pfx_base64)?;
            let raw_pass = str::from_utf8(passphrase)
                .map_err(|_redacted| eyre::eyre!("signing passphrase must be valid UTF-8"))?;
            let pass_trimmed = Zeroizing::new(raw_pass.trim_end_matches(['\r', '\n']).to_owned());
            eyre::ensure!(
                !pass_trimmed.is_empty() && !pass_trimmed.contains('\0'),
                "signing passphrase invalid"
            );

            let tools = self.resolve_tools()?;
            let temp_p12 = match &self.temp_root {
                Some(dir) => PrivateTempPfx::create_in_with_extension(dir, &p12_bytes, "p12")?,
                None => PrivateTempPfx::create_default_p12(&p12_bytes)?,
            };

            let staged_path =
                destination_parent.join(format!(".teamy-apksign-{}.apk", Uuid::new_v4()));
            let mut staged_guard = TempOutputGuard::new(staged_path.clone());

            let sign_result = run_apksigner_sign(
                &tools,
                temp_p12.path(),
                alias,
                pass_trimmed.as_str(),
                input_path,
                &staged_path,
            )
            .await;

            // Immediately shred and remove temporary PKCS#12 keystore and passphrase buffers
            // before inspecting exit status or running certificate verification.
            drop(temp_p12);
            drop(pass_trimmed);
            drop(p12_bytes);
            sign_result?;

            let cert = run_apksigner_verify(&tools, &staged_path, expected_signer_sha256).await?;

            let staged_to_publish = staged_guard
                .path()
                .ok_or_else(|| eyre::eyre!("staged APK path unavailable"))?;
            replace_file(staged_to_publish, destination_path)?;
            staged_guard.disarm();

            let signed_sha256 = verify_regular_file_and_hash(destination_path)?;
            Ok(SignedArtifactOutput {
                signed_sha256,
                signer_thumbprint_sha256: cert.thumbprint_sha256,
                signer_subject: cert.subject,
            })
        })
    }
}

async fn run_apksigner_sign(
    tools: &ApkSignerTools,
    keystore_path: &Path,
    alias: &str,
    passphrase: &str,
    input_path: &Path,
    staged_path: &Path,
) -> eyre::Result<()> {
    let mut sign_cmd = Command::new(&tools.java_exe);
    sign_cmd
        .arg("-Xmx256m")
        .arg("-jar")
        .arg(&tools.apksigner_jar)
        .arg("sign")
        .arg("--ks")
        .arg(keystore_path)
        .arg("--ks-type")
        .arg("PKCS12")
        .arg("--ks-key-alias")
        .arg(alias)
        .arg("--ks-pass")
        .arg(format!("env:{KS_PASS_ENV}"))
        .arg("--key-pass")
        .arg(format!("env:{KEY_PASS_ENV}"))
        .arg("--out")
        .arg(staged_path)
        .arg(input_path)
        .env(KS_PASS_ENV, passphrase)
        .env(KEY_PASS_ENV, passphrase)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    #[cfg(windows)]
    sign_cmd.creation_flags(CREATE_NO_WINDOW);

    let sign_status = time::timeout(APKSIGNER_TIMEOUT, sign_cmd.status())
        .await
        .map_err(|_timeout| eyre::eyre!("APK signing timed out"))?
        .map_err(|_io| eyre::eyre!("apksigner invocation failed"))?;
    eyre::ensure!(sign_status.success(), "APK signing failed");
    Ok(())
}

async fn run_apksigner_verify(
    tools: &ApkSignerTools,
    staged_path: &Path,
    expected_signer_sha256: &str,
) -> eyre::Result<ApkSignerCertificate> {
    let mut verify_cmd = Command::new(&tools.java_exe);
    verify_cmd
        .arg("-Xmx128m")
        .arg("-jar")
        .arg(&tools.apksigner_jar)
        .arg("verify")
        .arg("--print-certs")
        .arg(staged_path)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    #[cfg(windows)]
    verify_cmd.creation_flags(CREATE_NO_WINDOW);

    let verify_output = time::timeout(APKSIGNER_TIMEOUT, verify_cmd.output())
        .await
        .map_err(|_timeout| eyre::eyre!("APK signature verification timed out"))?
        .map_err(|_io| eyre::eyre!("apksigner verification invocation failed"))?;
    eyre::ensure!(
        verify_output.status.success(),
        "APK signature verification failed"
    );
    let verify_stdout = str::from_utf8(&verify_output.stdout)
        .map_err(|_redacted| eyre::eyre!("APK verification output was not UTF-8"))?;
    ApkSignerCertificate::parse_and_verify(verify_stdout, expected_signer_sha256)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::SensitivityTier;
    use std::env;
    use std::fs;

    #[tokio::test]
    async fn rejects_hash_mismatch_and_invalid_base64_before_invoking_apksigner() {
        let root = env::temp_dir().join(format!("teamy-apksigner-test-{}", Uuid::new_v4()));
        fs::create_dir_all(&root).unwrap();
        let artifact = root.join("aligned.apk");
        fs::write(&artifact, b"synthetic unsigned aligned apk").unwrap();
        let actual = verify_regular_file_and_hash(&artifact).unwrap();

        let signer = ApkSignerArtifactSigner::default().with_temp_root(root.join("tmp-sign"));

        let wrong_hash = SignArtifactRequest {
            account: "synthetic-account".into(),
            pfx_secret_ref: "op://Synthetic/AndroidSigning/keystore_base64".into(),
            passphrase_secret_ref: "op://Synthetic/AndroidSigning/keystore_passphrase".into(),
            tier: SensitivityTier::AppCodeSigning,
            artifact_path: artifact.to_string_lossy().into_owned(),
            expected_sha256: "0".repeat(64),
            target_app: "teamy-broker-android".into(),
            purpose: "synthetic hash mismatch test".into(),
            requesting_app: "teamy-broker-test".into(),
            timestamp_url: None,
            apk_signing_alias: Some("teamy-broker-release".into()),
            apk_expected_signer_sha256: Some("a".repeat(64)),
            apk_output_path: Some(root.join("signed.apk").to_string_lossy().into_owned()),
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

        assert!(!root.join("tmp-sign").exists());
        assert!(!root.join("signed.apk").exists());
        fs::remove_dir_all(&root).unwrap();
    }
}
