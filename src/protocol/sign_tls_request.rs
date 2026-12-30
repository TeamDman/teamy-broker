use super::AcquireRequest;
use super::Backend;
use super::SensitivityTier;
use facet::Facet;
use std::collections::HashSet;
use std::fmt;
use std::net::IpAddr;
use std::path::Path;

/// Default leaf certificate Common Name for `teamy-broker sign-tls`.
pub const DEFAULT_TLS_COMMON_NAME: &str = "localhost";
/// Default leaf certificate validity period in days (within Chromium/Edge TLS limits).
pub const DEFAULT_TLS_VALIDITY_DAYS: u16 = 395;
/// Minimum allowed leaf certificate validity period in days.
pub const MIN_TLS_VALIDITY_DAYS: u16 = 1;
/// Maximum allowed leaf certificate validity period in days (Chromium/Edge TLS limit).
pub const MAX_TLS_VALIDITY_DAYS: u16 = 397;
/// Maximum total number of Subject Alternative Name entries allowed on one loopback certificate.
pub const MAX_TLS_SANS: usize = 16;

/// Request for broker-internal loopback TLS leaf certificate issuance signed by the Root CA.
///
/// Raw Root CA private key bytes and passphrases never cross the IPC pipe; the broker loads the
/// referenced Root CA PKCS#12/PFX strictly in memory, verifies `expected_ca_sha256` (when set)
/// and `BasicConstraints(CA=true)`, generates a fresh ECDSA P-256 leaf keypair, writes the chain
/// PEM to `cert_out_path` and a user-private DACL-protected PKCS#8 PEM to `key_out_path`, zeroizes
/// all sensitive buffers, and returns only non-secret certificate metadata.
#[derive(Facet, Clone, PartialEq, Eq)]
pub struct SignTlsRequest {
    pub account: String,
    pub ca_pfx_secret_ref: String,
    pub ca_passphrase_secret_ref: String,
    #[facet(default, skip_serializing_if = Option::is_none)]
    pub expected_ca_sha256: Option<String>,
    pub cert_out_path: String,
    pub key_out_path: String,
    pub common_name: String,
    pub dns_names: Vec<String>,
    pub ip_addresses: Vec<String>,
    pub validity_days: u16,
    pub target_app: String,
    pub purpose: String,
    pub requesting_app: String,
}

impl fmt::Debug for SignTlsRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SignTlsRequest([redacted])")
    }
}

impl SignTlsRequest {
    /// Validate every wire boundary invariant before approval or filesystem access.
    ///
    /// # Errors
    /// Rejects invalid `op://` references, non-loopback CN/SANs, out-of-range validity days,
    /// relative or identical output paths, malformed SHA-256 pins, or control characters.
    pub fn validate(&self) -> eyre::Result<()> {
        for field in [
            &self.account,
            &self.ca_pfx_secret_ref,
            &self.ca_passphrase_secret_ref,
            &self.cert_out_path,
            &self.key_out_path,
            &self.purpose,
        ] {
            eyre::ensure!(
                !field.is_empty() && field.len() <= 1024 && !field.chars().any(char::is_control),
                "invalid TLS signing request metadata"
            );
        }
        for short_field in [&self.target_app, &self.requesting_app] {
            eyre::ensure!(
                !short_field.is_empty()
                    && short_field.len() <= 256
                    && !short_field.chars().any(char::is_control),
                "invalid TLS signing request metadata"
            );
        }
        eyre::ensure!(
            !self.account.starts_with('-'),
            "explicit account identifier required"
        );
        validate_secret_ref(&self.ca_pfx_secret_ref)?;
        validate_secret_ref(&self.ca_passphrase_secret_ref)?;

        if let Some(expected_ca) = &self.expected_ca_sha256 {
            eyre::ensure!(
                expected_ca.len() == 64 && expected_ca.bytes().all(|b| b.is_ascii_hexdigit()),
                "expected Root CA SHA-256 must be 64 hexadecimal characters"
            );
        }

        let cert_path = Path::new(&self.cert_out_path);
        let key_path = Path::new(&self.key_out_path);
        eyre::ensure!(
            cert_path.is_absolute() && cert_path.file_name().is_some(),
            "certificate output path must be an absolute file path"
        );
        eyre::ensure!(
            key_path.is_absolute() && key_path.file_name().is_some(),
            "private key output path must be an absolute file path"
        );
        eyre::ensure!(
            !self.cert_out_path.eq_ignore_ascii_case(&self.key_out_path),
            "certificate and private key output paths must be distinct"
        );

        validate_loopback_common_name(&self.common_name)?;

        let total_sans = self.dns_names.len().saturating_add(self.ip_addresses.len());
        eyre::ensure!(
            (1..=MAX_TLS_SANS).contains(&total_sans),
            "TLS certificate must specify between 1 and {MAX_TLS_SANS} loopback SANs"
        );

        let mut seen_dns = HashSet::with_capacity(self.dns_names.len());
        for dns in &self.dns_names {
            validate_loopback_dns(dns)?;
            eyre::ensure!(
                seen_dns.insert(dns.to_ascii_lowercase()),
                "duplicate DNS SAN entry"
            );
        }

        let mut seen_ips = HashSet::with_capacity(self.ip_addresses.len());
        for ip in &self.ip_addresses {
            let parsed = validate_loopback_ip(ip)?;
            eyre::ensure!(seen_ips.insert(parsed), "duplicate IP SAN entry");
        }

        eyre::ensure!(
            (MIN_TLS_VALIDITY_DAYS..=MAX_TLS_VALIDITY_DAYS).contains(&self.validity_days),
            "TLS certificate validity must be between {MIN_TLS_VALIDITY_DAYS} and {MAX_TLS_VALIDITY_DAYS} days"
        );

        Ok(())
    }

    /// Canonical display list of SAN entries (`DNS:...` followed by `IP:...`).
    #[must_use]
    pub fn formatted_sans(&self) -> Vec<String> {
        let mut sans = Vec::with_capacity(self.dns_names.len() + self.ip_addresses.len());
        for dns in &self.dns_names {
            sans.push(format!("DNS:{}", dns.to_ascii_lowercase()));
        }
        for ip in &self.ip_addresses {
            let rendered = ip
                .parse::<IpAddr>()
                .map_or_else(|_| ip.clone(), |parsed| parsed.to_string());
            sans.push(format!("IP:{rendered}"));
        }
        sans
    }

    /// Single-line comma-separated SAN summary for approval dialogs and mobile payloads.
    #[must_use]
    pub fn formatted_sans_summary(&self) -> String {
        self.formatted_sans().join(", ")
    }

    /// Canonical non-secret scope request identifying this local TLS certificate operation.
    #[must_use]
    pub fn signing_scope_request(&self) -> AcquireRequest {
        AcquireRequest {
            account: self.account.clone(),
            secret_ref: self.ca_pfx_secret_ref.clone(),
            purpose: self.purpose.clone(),
            requesting_app: self.requesting_app.clone(),
            destination: format!(
                "sign:{}:{}",
                SensitivityTier::LocalTlsCertificate.as_str(),
                self.target_app
            ),
            backend: Backend::Memory,
        }
    }

    /// Upstream read request for the base64-encoded Root CA PKCS#12/PFX blob.
    #[must_use]
    pub fn pfx_acquire_request(&self) -> AcquireRequest {
        self.signing_scope_request()
    }

    /// Upstream read request for the Root CA PKCS#12/PFX passphrase.
    #[must_use]
    pub fn passphrase_acquire_request(&self) -> AcquireRequest {
        AcquireRequest {
            account: self.account.clone(),
            secret_ref: self.ca_passphrase_secret_ref.clone(),
            purpose: self.purpose.clone(),
            requesting_app: self.requesting_app.clone(),
            destination: format!(
                "sign:{}:{}",
                SensitivityTier::LocalTlsCertificate.as_str(),
                self.target_app
            ),
            backend: Backend::Memory,
        }
    }
}

/// Validate that `common_name` is a loopback DNS hostname (`localhost`, `*.localhost`, or
/// `<label>.localhost`) or a loopback IP address (`127.0.0.1`, `::1`).
///
/// # Errors
/// Rejects public domains, non-loopback IPs, empty strings, whitespace, or control characters.
pub fn validate_loopback_common_name(common_name: &str) -> eyre::Result<()> {
    if validate_loopback_dns(common_name).is_ok() || validate_loopback_ip(common_name).is_ok() {
        return Ok(());
    }
    Err(eyre::eyre!(
        "common name must be a loopback hostname (localhost, *.localhost, *.localhost subdomain) or loopback IP"
    ))
}

/// Strictly validate that `name` is a loopback DNS name (`localhost`, `*.localhost`, or a valid
/// RFC 1123 subdomain beneath `.localhost`).
///
/// # Errors
/// Rejects non-loopback domains (such as `example.com`), trailing dots, extra wildcards,
/// malformed labels, whitespace, or control characters.
pub fn validate_loopback_dns(name: &str) -> eyre::Result<()> {
    eyre::ensure!(
        !name.is_empty()
            && name.len() <= 253
            && name.is_ascii()
            && !name
                .chars()
                .any(|ch| ch.is_control() || ch.is_ascii_whitespace()),
        "DNS SAN must be a valid loopback hostname"
    );
    let lower = name.to_ascii_lowercase();
    if lower == "localhost" || lower == "*.localhost" {
        return Ok(());
    }
    let Some(prefix) = lower.strip_suffix(".localhost") else {
        eyre::bail!("DNS SAN must be localhost, *.localhost, or a .localhost subdomain");
    };
    eyre::ensure!(
        !prefix.is_empty(),
        "DNS SAN must be a valid loopback hostname"
    );
    for label in prefix.split('.') {
        eyre::ensure!(
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'),
            "DNS SAN label is invalid"
        );
    }
    Ok(())
}

/// Strictly validate that `raw` parses as a loopback IPv4 (`127.0.0.1`..`127.255.255.254`) or
/// IPv6 (`::1`) address.
///
/// # Errors
/// Rejects non-IP strings, public or LAN IPs, `0.0.0.0`, `::`, `127.0.0.0`, `127.255.255.255`,
/// whitespace, or control characters.
pub fn validate_loopback_ip(raw: &str) -> eyre::Result<IpAddr> {
    eyre::ensure!(
        !raw.is_empty()
            && raw.len() <= 64
            && !raw
                .chars()
                .any(|ch| ch.is_control() || ch.is_ascii_whitespace()),
        "IP SAN is invalid"
    );
    let addr: IpAddr = raw
        .parse()
        .map_err(|_redacted| eyre::eyre!("IP SAN must be a valid IPv4 or IPv6 address"))?;
    let allowed = match addr {
        IpAddr::V4(v4) => {
            let octets = v4.octets();
            v4.is_loopback() && octets[3] != 0 && octets[3] != 255
        }
        IpAddr::V6(v6) => v6.is_loopback(),
    };
    eyre::ensure!(
        allowed,
        "IP SAN must be a loopback address (such as 127.0.0.1 or ::1)"
    );
    Ok(addr)
}

fn validate_secret_ref(reference: &str) -> eyre::Result<()> {
    eyre::ensure!(
        reference.starts_with("op://"),
        "secret reference must start with op://"
    );
    let segments: Vec<&str> = reference[5..].split('/').collect();
    eyre::ensure!(
        segments.len() >= 3 && segments.iter().all(|seg| !seg.is_empty()),
        "explicit op://YourVault/item/field reference required"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn valid_request() -> SignTlsRequest {
        SignTlsRequest {
            account: "synthetic-account".into(),
            ca_pfx_secret_ref: "op://Synthetic/RootCA/pfx_base64".into(),
            ca_passphrase_secret_ref: "op://Synthetic/RootCA/pfx_passphrase".into(),
            expected_ca_sha256: Some("a".repeat(64)),
            cert_out_path: r"C:\Temp\localhost.crt".into(),
            key_out_path: r"C:\Temp\localhost.key".into(),
            common_name: DEFAULT_TLS_COMMON_NAME.into(),
            dns_names: vec!["localhost".into()],
            ip_addresses: vec!["127.0.0.1".into(), "::1".into()],
            validity_days: DEFAULT_TLS_VALIDITY_DAYS,
            target_app: "teamy-downloader".into(),
            purpose: "Issue local loopback TLS certificate".into(),
            requesting_app: "teamy-broker-cli".into(),
        }
    }

    #[test]
    fn accepts_loopback_sans_valid_bounds_and_redacts_debug() {
        let req = valid_request();
        req.validate().unwrap();
        assert_eq!(
            req.formatted_sans(),
            vec!["DNS:localhost", "IP:127.0.0.1", "IP:::1"]
        );
        assert_eq!(
            req.formatted_sans_summary(),
            "DNS:localhost, IP:127.0.0.1, IP:::1"
        );
        assert_eq!(
            req.signing_scope_request().destination,
            "sign:local-tls-signing:teamy-downloader"
        );
        assert!(!format!("{req:?}").contains("synthetic-account"));
        assert!(!format!("{req:?}").contains("RootCA"));

        for dns in [
            "localhost",
            "*.localhost",
            "api.localhost",
            "my-app.sub.localhost",
        ] {
            validate_loopback_dns(dns).unwrap();
        }
        for ip in ["127.0.0.1", "127.0.0.2", "::1"] {
            let _ = validate_loopback_ip(ip).unwrap();
        }
        for days in [
            MIN_TLS_VALIDITY_DAYS,
            DEFAULT_TLS_VALIDITY_DAYS,
            MAX_TLS_VALIDITY_DAYS,
        ] {
            let mut bounded = valid_request();
            bounded.validity_days = days;
            bounded.validate().unwrap();
        }

        let mut no_pin = valid_request();
        no_pin.expected_ca_sha256 = None;
        no_pin.validate().unwrap();
    }

    #[test]
    fn rejects_non_loopback_domains_public_ips_bad_validity_and_path_mistakes() {
        for bad_dns in [
            "",
            "example.com",
            "localhost.example.com",
            "evil-localhost",
            "*.example.com",
            "*.*.localhost",
            "*.sub.localhost",
            ".localhost",
            "..localhost",
            "-bad.localhost",
            "bad-.localhost",
            "localhost.",
            "127.0.0.1",
            "local host",
        ] {
            let _ = validate_loopback_dns(bad_dns).unwrap_err();
        }

        for bad_ip in [
            "",
            "0.0.0.0",
            "::",
            "8.8.8.8",
            "1.1.1.1",
            "10.0.0.1",
            "192.168.1.1",
            "127.0.0.0",
            "127.255.255.255",
            "2001:db8::1",
            "localhost",
        ] {
            let _ = validate_loopback_ip(bad_ip).unwrap_err();
        }

        for bad_days in [0_u16, 398_u16, 1000_u16] {
            let mut req = valid_request();
            req.validity_days = bad_days;
            let _ = req.validate().unwrap_err();
        }

        let mut bad_cn = valid_request();
        bad_cn.common_name = "example.com".into();
        let _ = bad_cn.validate().unwrap_err();

        let mut empty_sans = valid_request();
        empty_sans.dns_names.clear();
        empty_sans.ip_addresses.clear();
        let _ = empty_sans.validate().unwrap_err();

        let mut dup_dns = valid_request();
        dup_dns.dns_names = vec!["localhost".into(), "LOCALHOST".into()];
        let _ = dup_dns.validate().unwrap_err();

        let mut dup_ip = valid_request();
        dup_ip.ip_addresses = vec!["::1".into(), "0:0:0:0:0:0:0:1".into()];
        let _ = dup_ip.validate().unwrap_err();

        let mut same_paths = valid_request();
        same_paths.key_out_path = same_paths.cert_out_path.clone();
        let _ = same_paths.validate().unwrap_err();

        let mut rel_cert = valid_request();
        rel_cert.cert_out_path = r"relative\localhost.crt".into();
        let _ = rel_cert.validate().unwrap_err();

        let mut rel_key = valid_request();
        rel_key.key_out_path = r"relative\localhost.key".into();
        let _ = rel_key.validate().unwrap_err();

        let mut bad_sha = valid_request();
        bad_sha.expected_ca_sha256 = Some("not-64-hex".into());
        let _ = bad_sha.validate().unwrap_err();

        let mut bad_ref = valid_request();
        bad_ref.ca_pfx_secret_ref = "https://not-op".into();
        let _ = bad_ref.validate().unwrap_err();
    }
}
