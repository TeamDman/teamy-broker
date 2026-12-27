use crate::platform::atomic_file::replace_file;
use facet::Facet;
use std::fs;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::Path;
use uuid::Uuid;

/// Non-secret Tier 1 update manifest emitted alongside a signed service binary.
///
/// Matches the schema consumed by `teamy-mft service upgrade --signed --manifest <path>`.
#[derive(Facet, Debug, Clone, PartialEq, Eq)]
#[facet(deny_unknown_fields)]
pub struct SignedUpdateManifest {
    pub schema_version: u32,
    pub target_service: String,
    pub app_version: String,
    pub git_revision: String,
    pub build_unix_ms: u64,
    pub update_sequence: u64,
    pub exe_sha256: String,
}

impl SignedUpdateManifest {
    pub const SCHEMA_VERSION: u32 = 1;

    /// Validate all manifest invariants before writing to disk.
    ///
    /// # Errors
    /// Rejects wrong schema version, empty/control metadata fields, zero sequence/timestamp,
    /// or non-64-char hex `exe_sha256`.
    pub fn validate(&self) -> eyre::Result<()> {
        eyre::ensure!(
            self.schema_version == Self::SCHEMA_VERSION,
            "unsupported manifest schema_version"
        );
        for field in [&self.target_service, &self.app_version, &self.git_revision] {
            eyre::ensure!(
                !field.is_empty() && field.len() <= 256 && !field.chars().any(char::is_control),
                "invalid signed update manifest field"
            );
        }
        eyre::ensure!(self.build_unix_ms > 0, "manifest build_unix_ms must be > 0");
        eyre::ensure!(
            self.update_sequence > 0,
            "manifest update_sequence must be > 0"
        );
        eyre::ensure!(
            self.exe_sha256.len() == 64 && self.exe_sha256.bytes().all(|b| b.is_ascii_hexdigit()),
            "manifest exe_sha256 must be 64 hexadecimal characters"
        );
        Ok(())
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
    use std::env;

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
        let text = fs::read_to_string(&path).unwrap();
        let decoded: SignedUpdateManifest = facet_json::from_str(&text).unwrap();
        assert_eq!(decoded, manifest);
        fs::remove_dir_all(&root).unwrap();
    }
}
