use super::MAX_APP_SIGNING_DURATION_SECS;
use super::MAX_REMEMBER_DURATION_SECS;
use super::MAX_SERVICE_UPDATE_DURATION_SECS;
use facet::Facet;
use std::fmt;

/// Sensitivity tier governing approval friction, default behavior, and maximum remembered grant duration.
#[derive(Facet, Debug, Default, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
#[facet(rename_all = "kebab-case")]
pub enum SensitivityTier {
    /// Routine API keys and standard secrets (default `15m (once)`, hard cap 7 days).
    #[default]
    StandardSecret,
    /// Tier 2 user-space executable and script code signing (default single-use `Once`, hard cap 4 hours).
    AppCodeSigning,
    /// Tier 1 privileged service update signing (default single-use `Once`, hard cap 30 minutes).
    PrivilegedServiceUpdate,
    /// Local loopback TLS leaf certificate issuance signed by the Root CA (strictly single-use; never remembered).
    #[facet(rename = "local-tls-signing")]
    LocalTlsCertificate,
}

impl SensitivityTier {
    /// Canonical kebab-case wire identifier.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::StandardSecret => "standard-secret",
            Self::AppCodeSigning => "app-code-signing",
            Self::PrivilegedServiceUpdate => "privileged-service-update",
            Self::LocalTlsCertificate => "local-tls-signing",
        }
    }

    /// Human-readable tier badge text for approval dialogs and operator summaries.
    #[must_use]
    pub const fn display_label(self) -> &'static str {
        match self {
            Self::StandardSecret => "Standard secret",
            Self::AppCodeSigning => "Tier 2 — App & script signing",
            Self::PrivilegedServiceUpdate => "Tier 1 — Privileged service update",
            Self::LocalTlsCertificate => "Local TLS Certificate (Root CA)",
        }
    }

    /// Whether this tier represents a broker-internal code-signing or certificate-issuance operation.
    #[must_use]
    pub const fn is_signing(self) -> bool {
        matches!(
            self,
            Self::AppCodeSigning | Self::PrivilegedServiceUpdate | Self::LocalTlsCertificate
        )
    }

    /// Protocol hard upper bound in whole seconds for remembered grants in this tier.
    #[must_use]
    pub const fn hard_cap_secs(self) -> u64 {
        match self {
            Self::StandardSecret => MAX_REMEMBER_DURATION_SECS,
            Self::AppCodeSigning => MAX_APP_SIGNING_DURATION_SECS,
            Self::PrivilegedServiceUpdate => MAX_SERVICE_UPDATE_DURATION_SECS,
            Self::LocalTlsCertificate => 0,
        }
    }

    /// Derive the sensitivity tier from a canonical remembered-grant destination string.
    #[must_use]
    pub fn from_grant_destination(destination: &str) -> Self {
        if destination.starts_with("sign:privileged-service-update:") {
            Self::PrivilegedServiceUpdate
        } else if destination.starts_with("sign:app-code-signing:") {
            Self::AppCodeSigning
        } else if destination.starts_with("sign:local-tls-signing:") {
            Self::LocalTlsCertificate
        } else {
            Self::StandardSecret
        }
    }
}

impl fmt::Display for SensitivityTier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kebab_case_json_roundtrip_and_hard_caps_match_tier_policy() {
        for (tier, wire, cap, is_signing) in [
            (
                SensitivityTier::StandardSecret,
                r#""standard-secret""#,
                604_800_u64,
                false,
            ),
            (
                SensitivityTier::AppCodeSigning,
                r#""app-code-signing""#,
                14_400_u64,
                true,
            ),
            (
                SensitivityTier::PrivilegedServiceUpdate,
                r#""privileged-service-update""#,
                1_800_u64,
                true,
            ),
            (
                SensitivityTier::LocalTlsCertificate,
                r#""local-tls-signing""#,
                0_u64,
                true,
            ),
        ] {
            let encoded = facet_json::to_string(&tier).unwrap();
            assert_eq!(encoded, wire);
            let decoded: SensitivityTier = facet_json::from_str(&encoded).unwrap();
            assert_eq!(decoded, tier);
            assert_eq!(tier.hard_cap_secs(), cap);
            assert_eq!(tier.is_signing(), is_signing);
        }
        assert_eq!(
            SensitivityTier::from_grant_destination("https://api.example.invalid"),
            SensitivityTier::StandardSecret
        );
        assert_eq!(
            SensitivityTier::from_grant_destination("sign:app-code-signing:teamy-mover"),
            SensitivityTier::AppCodeSigning
        );
        assert_eq!(
            SensitivityTier::from_grant_destination(
                "sign:privileged-service-update:teamy-mft-daemon"
            ),
            SensitivityTier::PrivilegedServiceUpdate
        );
        assert_eq!(
            SensitivityTier::from_grant_destination("sign:local-tls-signing:teamy-downloader"),
            SensitivityTier::LocalTlsCertificate
        );
    }
}
