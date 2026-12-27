use super::PhoneProfile;
use super::TailscaleTailnetIpv4Addr;
use super::TailscaleTailnetNodeId;
use std::fmt;

const MAX_CONNECTION_STRING_LEN: usize = 1024;

/// Non-secret copyable Tailscale connection URI shared between desktop CLI and Android.
///
/// Format:
/// `teamy-broker-connect://v1?desktop=<DESKTOP_IP>&phone=<PHONE_IP>&desktop_node=<DESKTOP_NODE>&phone_node=<PHONE_NODE>`
///
/// Carries only the four Tailscale peer-scope fields with zero keys, certificates, or secrets.
/// Fields remain private so the distinct `desktop != phone` invariant always holds.
#[derive(Clone, PartialEq, Eq)]
pub struct PhoneConnectionString {
    desktop: TailscaleTailnetIpv4Addr,
    phone: TailscaleTailnetIpv4Addr,
    desktop_node: TailscaleTailnetNodeId,
    phone_node: TailscaleTailnetNodeId,
}

impl PhoneConnectionString {
    /// Canonical scheme, version authority, and query prefix.
    pub const PREFIX: &'static str = "teamy-broker-connect://v1?";

    /// Construct a validated connection string from already-typed Tailscale scope values.
    ///
    /// # Errors
    /// Rejects identical desktop and phone Tailscale IPv4 addresses.
    pub fn new(
        desktop: TailscaleTailnetIpv4Addr,
        phone: TailscaleTailnetIpv4Addr,
        desktop_node: TailscaleTailnetNodeId,
        phone_node: TailscaleTailnetNodeId,
    ) -> eyre::Result<Self> {
        eyre::ensure!(
            desktop != phone,
            "connection string desktop and phone IP addresses must differ"
        );
        Ok(Self {
            desktop,
            phone,
            desktop_node,
            phone_node,
        })
    }

    /// Build a connection string from a runtime [`PhoneProfile`].
    #[must_use]
    pub fn from_profile(profile: &PhoneProfile) -> Self {
        Self {
            desktop: profile.desktop,
            phone: profile.phone,
            desktop_node: profile.desktop_node.clone(),
            phone_node: profile.phone_node.clone(),
        }
    }

    /// Parse and validate a `teamy-broker-connect://v1?...` URI strictly.
    ///
    /// # Errors
    /// Rejects non-ASCII input, whitespace, fragments, wrong scheme/version, duplicate, unknown,
    /// or missing query keys, invalid Tailscale CGNAT addresses or node IDs, and identical peers.
    /// Error messages never echo raw input.
    pub fn parse(raw: &str) -> eyre::Result<Self> {
        eyre::ensure!(
            !raw.is_empty()
                && raw.len() <= MAX_CONNECTION_STRING_LEN
                && raw.bytes().all(|byte| (0x21..=0x7E).contains(&byte))
                && !raw.contains('#'),
            "phone connection string rejected"
        );
        let query = raw
            .strip_prefix(Self::PREFIX)
            .ok_or_else(|| eyre::eyre!("connection string must start with {}", Self::PREFIX))?;
        eyre::ensure!(!query.is_empty(), "phone connection string rejected");

        let mut desktop: Option<TailscaleTailnetIpv4Addr> = None;
        let mut phone: Option<TailscaleTailnetIpv4Addr> = None;
        let mut desktop_node: Option<TailscaleTailnetNodeId> = None;
        let mut phone_node: Option<TailscaleTailnetNodeId> = None;

        for pair in query.split('&') {
            let (key, value) = pair
                .split_once('=')
                .ok_or_else(|| eyre::eyre!("phone connection string rejected"))?;
            eyre::ensure!(
                !key.is_empty() && !value.is_empty() && !value.contains('='),
                "phone connection string rejected"
            );
            match key {
                "desktop" => {
                    eyre::ensure!(
                        desktop.is_none(),
                        "duplicate query parameter in connection string"
                    );
                    desktop = Some(value.parse()?);
                }
                "phone" => {
                    eyre::ensure!(
                        phone.is_none(),
                        "duplicate query parameter in connection string"
                    );
                    phone = Some(value.parse()?);
                }
                "desktop_node" => {
                    eyre::ensure!(
                        desktop_node.is_none(),
                        "duplicate query parameter in connection string"
                    );
                    desktop_node = Some(TailscaleTailnetNodeId::try_from(value.to_owned())?);
                }
                "phone_node" => {
                    eyre::ensure!(
                        phone_node.is_none(),
                        "duplicate query parameter in connection string"
                    );
                    phone_node = Some(TailscaleTailnetNodeId::try_from(value.to_owned())?);
                }
                _ => {
                    eyre::bail!("unknown query parameter in connection string");
                }
            }
        }

        let desktop = desktop
            .ok_or_else(|| eyre::eyre!("missing required query parameter in connection string"))?;
        let phone = phone
            .ok_or_else(|| eyre::eyre!("missing required query parameter in connection string"))?;
        let desktop_node = desktop_node
            .ok_or_else(|| eyre::eyre!("missing required query parameter in connection string"))?;
        let phone_node = phone_node
            .ok_or_else(|| eyre::eyre!("missing required query parameter in connection string"))?;

        Self::new(desktop, phone, desktop_node, phone_node)
    }

    /// Render the canonical one-line ASCII connection URI.
    #[must_use]
    pub fn to_uri_string(&self) -> String {
        format!(
            "{}desktop={}&phone={}&desktop_node={}&phone_node={}",
            Self::PREFIX,
            self.desktop.get(),
            self.phone.get(),
            self.desktop_node.as_str(),
            self.phone_node.as_str(),
        )
    }

    #[must_use]
    pub const fn desktop(&self) -> TailscaleTailnetIpv4Addr {
        self.desktop
    }

    #[must_use]
    pub const fn phone(&self) -> TailscaleTailnetIpv4Addr {
        self.phone
    }

    #[must_use]
    pub fn desktop_node(&self) -> &TailscaleTailnetNodeId {
        &self.desktop_node
    }

    #[must_use]
    pub fn phone_node(&self) -> &TailscaleTailnetNodeId {
        &self.phone_node
    }
}

impl fmt::Debug for PhoneConnectionString {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PhoneConnectionString([redacted])")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::broker::phone::config::phone_profile::synthetic;

    #[test]
    fn roundtrip_from_profile_and_redacted_debug() {
        let profile = synthetic();
        let connection = PhoneConnectionString::from_profile(&profile);
        let uri = connection.to_uri_string();
        assert_eq!(
            uri,
            "teamy-broker-connect://v1?desktop=100.64.0.1&phone=100.64.0.2&desktop_node=test-desktop&phone_node=test-phone"
        );
        let parsed = PhoneConnectionString::parse(&uri).unwrap();
        assert_eq!(parsed, connection);
        assert_eq!(parsed.desktop(), profile.desktop);
        assert_eq!(parsed.phone(), profile.phone);
        assert_eq!(parsed.desktop_node(), &profile.desktop_node);
        assert_eq!(parsed.phone_node(), &profile.phone_node);
        assert_eq!(format!("{parsed:?}"), "PhoneConnectionString([redacted])");
    }

    #[test]
    fn parse_accepts_reordered_exact_query_keys() {
        let uri = "teamy-broker-connect://v1?phone_node=test-phone&phone=100.64.0.2&desktop_node=test-desktop&desktop=100.64.0.1";
        let parsed = PhoneConnectionString::parse(uri).unwrap();
        assert_eq!(
            parsed.to_uri_string(),
            "teamy-broker-connect://v1?desktop=100.64.0.1&phone=100.64.0.2&desktop_node=test-desktop&phone_node=test-phone"
        );
    }

    #[test]
    fn parse_rejects_malformed_duplicate_unknown_missing_and_invalid_values() {
        let cases = [
            "",
            "https://v1?desktop=100.64.0.1&phone=100.64.0.2&desktop_node=a&phone_node=b",
            "teamy-broker-connect://v2?desktop=100.64.0.1&phone=100.64.0.2&desktop_node=a&phone_node=b",
            "teamy-broker-connect://v1",
            "teamy-broker-connect://v1?",
            // Trailing/leading whitespace or newline
            " teamy-broker-connect://v1?desktop=100.64.0.1&phone=100.64.0.2&desktop_node=a&phone_node=b",
            "teamy-broker-connect://v1?desktop=100.64.0.1&phone=100.64.0.2&desktop_node=a&phone_node=b\n",
            // Fragment
            "teamy-broker-connect://v1?desktop=100.64.0.1&phone=100.64.0.2&desktop_node=a&phone_node=b#frag",
            // Missing key
            "teamy-broker-connect://v1?desktop=100.64.0.1&phone=100.64.0.2&desktop_node=a",
            // Unknown key
            "teamy-broker-connect://v1?desktop=100.64.0.1&phone=100.64.0.2&desktop_node=a&phone_node=b&extra=1",
            // Duplicate key
            "teamy-broker-connect://v1?desktop=100.64.0.1&desktop=100.64.0.1&phone=100.64.0.2&desktop_node=a&phone_node=b",
            // Trailing ampersand / empty segment
            "teamy-broker-connect://v1?desktop=100.64.0.1&phone=100.64.0.2&desktop_node=a&phone_node=b&",
            // Empty value
            "teamy-broker-connect://v1?desktop=100.64.0.1&phone=100.64.0.2&desktop_node=&phone_node=b",
            // Extra equals in value
            "teamy-broker-connect://v1?desktop=100.64.0.1&phone=100.64.0.2&desktop_node=a=c&phone_node=b",
            // Identical desktop and phone IP
            "teamy-broker-connect://v1?desktop=100.64.0.1&phone=100.64.0.1&desktop_node=a&phone_node=b",
            // Non-CGNAT IP
            "teamy-broker-connect://v1?desktop=127.0.0.1&phone=100.64.0.2&desktop_node=a&phone_node=b",
            // Invalid node ID character
            "teamy-broker-connect://v1?desktop=100.64.0.1&phone=100.64.0.2&desktop_node=a/b&phone_node=b",
            // Non-ASCII
            "teamy-broker-connect://v1?desktop=100.64.0.1&phone=100.64.0.2&desktop_node=privaté&phone_node=b",
        ];

        for raw in cases {
            let error = PhoneConnectionString::parse(raw).unwrap_err();
            let message = error.to_string();
            assert!(!message.contains("100.64"), "leaked IP in error: {message}");
            assert!(
                !message.contains("privaté"),
                "leaked node in error: {message}"
            );
        }
    }
}
