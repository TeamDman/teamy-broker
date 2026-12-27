/// Non-secret Android APK signer metadata parsed from `apksigner verify --print-certs`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApkSignerCertificate {
    pub thumbprint_sha256: String,
    pub subject: String,
}

impl ApkSignerCertificate {
    /// Parse `apksigner verify --print-certs` stdout and verify that there is exactly one
    /// `Signer #1` SHA-256 digest matching `expected_sha256` case-insensitively.
    ///
    /// # Errors
    /// Rejects malformed digests, missing or duplicate signer certificates, or fingerprint mismatch.
    pub fn parse_and_verify(output: &str, expected_sha256: &str) -> eyre::Result<Self> {
        eyre::ensure!(
            expected_sha256.len() == 64 && expected_sha256.bytes().all(|b| b.is_ascii_hexdigit()),
            "expected APK signer SHA-256 must be 64 hexadecimal characters"
        );

        let mut sha256_matches = Vec::new();
        let mut subject: Option<String> = None;

        for raw_line in output.lines() {
            let line = raw_line.trim();
            if let Some(rest) = line.strip_prefix("Signer #1 certificate SHA-256 digest:") {
                let digest = rest.trim();
                eyre::ensure!(
                    digest.len() == 64 && digest.bytes().all(|b| b.is_ascii_hexdigit()),
                    "invalid APK signer certificate SHA-256 digest"
                );
                sha256_matches.push(digest.to_ascii_uppercase());
            } else if let Some(rest) = line.strip_prefix("Signer #1 certificate DN:") {
                let dn = rest.trim();
                if !dn.is_empty() {
                    subject = Some(dn.to_owned());
                }
            } else if line.starts_with("Signer #2 ") {
                eyre::bail!("multiple APK signers are not permitted");
            }
        }

        eyre::ensure!(
            sha256_matches.len() == 1,
            "APK signer certificate SHA-256 verification output missing or ambiguous"
        );
        let thumbprint_sha256 = sha256_matches.remove(0);
        eyre::ensure!(
            thumbprint_sha256.eq_ignore_ascii_case(expected_sha256),
            "APK signer certificate SHA-256 does not match expected fingerprint"
        );

        Ok(Self {
            thumbprint_sha256,
            subject: subject.unwrap_or_else(|| "Android APK Signer".to_owned()),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_verified_apksigner_certificate_and_rejects_mismatches() {
        let expected = "a1b2c3d4".repeat(8);
        let stdout = format!(
            "Signer #1 certificate DN: CN=Synthetic Android Release, O=TeamyTest\n\
             Signer #1 certificate SHA-256 digest: {expected}\n\
             Signer #1 certificate SHA-1 digest: 0000000000000000000000000000000000000000\n"
        );
        let parsed = ApkSignerCertificate::parse_and_verify(&stdout, &expected).unwrap();
        assert_eq!(parsed.thumbprint_sha256, expected.to_ascii_uppercase());
        assert_eq!(parsed.subject, "CN=Synthetic Android Release, O=TeamyTest");

        // Mismatch fails closed.
        drop(ApkSignerCertificate::parse_and_verify(&stdout, &"f".repeat(64)).unwrap_err());

        // Missing digest fails closed.
        drop(
            ApkSignerCertificate::parse_and_verify(
                "Signer #1 certificate DN: CN=OnlyDn",
                &expected,
            )
            .unwrap_err(),
        );

        // Multiple signers fail closed.
        let multi = format!(
            "{stdout}Signer #2 certificate SHA-256 digest: {}\n",
            "b".repeat(64)
        );
        drop(ApkSignerCertificate::parse_and_verify(&multi, &expected).unwrap_err());
    }
}
