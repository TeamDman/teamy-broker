use crate::platform::atomic_file::replace_file;
pub use crate::protocol::SignedUpdateManifest;
use std::fs;
use std::fs::File;
use std::fs::OpenOptions;
use std::io::Read;
use std::io::Write;
use std::path::Path;
use std::str;
use uuid::Uuid;

const MAX_MANIFEST_FILE_BYTES: usize = 8 * 1024;

impl SignedUpdateManifest {
    /// Load and validate a `SignedUpdateManifest` JSON file from disk.
    ///
    /// # Errors
    /// Fails if the file cannot be read, exceeds size limits, fails strict JSON decoding, or violates schema invariants.
    pub fn load_from_path(source: &Path) -> eyre::Result<Self> {
        eyre::ensure!(source.is_absolute(), "manifest input path must be absolute");
        let file = File::open(source)?;
        let mut bytes = Vec::new();
        file.take(u64::try_from(MAX_MANIFEST_FILE_BYTES + 1)?)
            .read_to_end(&mut bytes)?;
        eyre::ensure!(
            bytes.len() <= MAX_MANIFEST_FILE_BYTES,
            "manifest file exceeds maximum allowed size"
        );
        let text = str::from_utf8(&bytes)?;
        let manifest: Self = facet_json::from_str(text)?;
        manifest.validate()?;
        Ok(manifest)
    }

    /// Atomically serialize and publish the manifest to `destination`.
    ///
    /// # Errors
    /// Fails on validation, serialization, parent directory creation, or atomic replacement errors.
    pub fn save_to_path(&self, destination: &Path) -> eyre::Result<()> {
        self.validate()?;
        eyre::ensure!(
            destination.is_absolute(),
            "manifest output path must be absolute"
        );
        let parent = destination
            .parent()
            .ok_or_else(|| eyre::eyre!("manifest parent directory unavailable"))?;
        fs::create_dir_all(parent)?;
        let encoded = facet_json::to_string_pretty(self)?;
        let temporary = parent.join(format!("manifest-{}.tmp", Uuid::new_v4()));
        let result = (|| -> eyre::Result<()> {
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&temporary)?;
            file.write_all(encoded.as_bytes())?;
            file.write_all(b"\n")?;
            file.sync_all()?;
            drop(file);
            replace_file(&temporary, destination).map_err(Into::into)
        })();
        let _ = fs::remove_file(&temporary);
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::Digest;
    use sha2::Sha256;
    use std::env;

    // Must match `UpdateManifestPayloadTest.GOLDEN_SHA256` in `android/tests/UpdateManifestPayloadTest.java` byte-for-byte.
    const GOLDEN_SHA256: &str = "d297da2ca2bb534ac08f3826ad3e9377a5d7d14dc7cf142fff36a18bd0f6efc6";

    #[test]
    fn validates_and_roundtrips_manifest_json() {
        let root = env::temp_dir().join(format!("teamy-manifest-test-{}", Uuid::new_v4()));
        let path = root.join("update-manifest.json");
        let manifest = SignedUpdateManifest {
            schema_version: SignedUpdateManifest::SCHEMA_VERSION,
            target_service: "teamy-mft-daemon".into(),
            app_version: "0.2.0".into(),
            git_revision: "abcdef123456".into(),
            build_unix_ms: 1_700_000_000_000,
            update_sequence: 7,
            exe_sha256: "B".repeat(64),
        };
        manifest.save_to_path(&path).unwrap();
        let decoded = SignedUpdateManifest::load_from_path(&path).unwrap();
        assert_eq!(decoded, manifest);
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn canonical_signing_payload_matches_cross_repo_golden_sha256() {
        let manifest = SignedUpdateManifest {
            schema_version: SignedUpdateManifest::SCHEMA_VERSION,
            target_service: "teamy-mft-daemon".into(),
            app_version: "0.7.1".into(),
            git_revision: "d0495be".into(),
            build_unix_ms: 1_770_000_000_000,
            update_sequence: 42,
            exe_sha256: "A".repeat(64),
        };
        let payload = manifest.canonical_signing_payload().unwrap();
        let expected_text = format!(
            "teamy-mft-signed-update-manifest-v1\n\
             schema_version=1\n\
             target_service=teamy-mft-daemon\n\
             app_version=0.7.1\n\
             git_revision=d0495be\n\
             build_unix_ms=1770000000000\n\
             update_sequence=42\n\
             exe_sha256={}\n",
            "a".repeat(64)
        );
        assert_eq!(payload, expected_text.as_bytes());
        let digest = format!("{:x}", Sha256::digest(&payload));
        assert_eq!(digest, GOLDEN_SHA256);

        let mut untrimmed = manifest.clone();
        untrimmed.target_service = " teamy-mft-daemon".into();
        let _ = untrimmed.validate().unwrap_err();
    }
}
