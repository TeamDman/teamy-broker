use facet::Facet;

/// Non-secret Tier 1 update manifest emitted alongside a signed service binary.
///
/// Matches the schema and canonical signing payload consumed by
/// `teamy-mft service upgrade --signed --manifest <path>`.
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

    /// Validate all manifest invariants before serialization, transmission, or co-signing.
    ///
    /// # Errors
    /// Rejects wrong schema version, empty/untrimmed/control/overlong metadata fields,
    /// zero sequence/timestamp, or non-64-char hex `exe_sha256`.
    pub fn validate(&self) -> eyre::Result<()> {
        eyre::ensure!(
            self.schema_version == Self::SCHEMA_VERSION,
            "unsupported manifest schema_version"
        );
        for field in [&self.target_service, &self.app_version, &self.git_revision] {
            eyre::ensure!(
                !field.is_empty()
                    && field.len() <= 256
                    && field == field.trim()
                    && !field.chars().any(char::is_control),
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

    /// Build the exact canonical UTF-8 payload signed by the Phase 4 phone hardware co-signer
    /// and verified by `teamy-mft-daemon`.
    ///
    /// # Errors
    /// Returns an error if the manifest fails validation.
    pub fn canonical_signing_payload(&self) -> eyre::Result<Vec<u8>> {
        self.validate()?;
        let exe_sha256 = self.exe_sha256.to_ascii_lowercase();
        let payload = format!(
            "teamy-mft-signed-update-manifest-v1\n\
             schema_version={}\n\
             target_service={}\n\
             app_version={}\n\
             git_revision={}\n\
             build_unix_ms={}\n\
             update_sequence={}\n\
             exe_sha256={exe_sha256}\n",
            self.schema_version,
            self.target_service,
            self.app_version,
            self.git_revision,
            self.build_unix_ms,
            self.update_sequence,
        );
        Ok(payload.into_bytes())
    }
}
