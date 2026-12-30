use crate::broker::app_request::AppRequest;
use crate::broker::sign_tls_command_request::SignTlsCommandRequest;
use crate::paths::AppHome;
use crate::protocol::sign_tls_request::DEFAULT_TLS_COMMON_NAME;
use crate::protocol::sign_tls_request::DEFAULT_TLS_VALIDITY_DAYS;
use crate::protocol::sign_tls_request::MAX_TLS_SANS;
use crate::protocol::sign_tls_request::MAX_TLS_VALIDITY_DAYS;
use crate::protocol::sign_tls_request::MIN_TLS_VALIDITY_DAYS;
use crate::protocol::sign_tls_request::validate_loopback_common_name;
use crate::protocol::sign_tls_request::validate_loopback_dns;
use crate::protocol::sign_tls_request::validate_loopback_ip;
use arbitrary::Arbitrary;
use facet::Facet;
use figue as args;
use std::collections::HashSet;
use std::env;
use std::net::IpAddr;
use std::path::PathBuf;

const DEFAULT_REQUESTING_APP: &str = "teamy-broker-cli";

#[derive(Facet, Arbitrary, Debug, PartialEq)]
#[facet(rename_all = "kebab-case")]
pub struct SignTlsArgs {
    /// Output path for the full certificate chain PEM (leaf certificate + Root CA certificate).
    #[facet(args::named)]
    pub cert_out: String,
    /// Output path for the leaf ECDSA P-256 PKCS#8 private key PEM (written with user-only DACL).
    #[facet(args::named)]
    pub key_out: String,
    /// Target local application identity receiving this loopback TLS certificate.
    #[facet(args::named)]
    pub target_app: String,
    /// Operator-visible reason for issuing this local TLS certificate.
    #[facet(args::named)]
    pub purpose: String,
    /// Leaf certificate Common Name (defaults to `localhost`; restricted to loopback).
    #[facet(args::named)]
    pub common_name: Option<String>,
    /// Repeatable loopback DNS SAN entry (`localhost`, `*.localhost`, or `<name>.localhost`).
    #[facet(args::named, default)]
    pub dns: Vec<String>,
    /// Repeatable loopback IP SAN entry (`127.0.0.1` or `::1`).
    #[facet(args::named, default)]
    pub ip: Vec<String>,
    /// Leaf certificate validity period in days (`1..=397`, defaults to `395`).
    #[facet(args::named)]
    pub validity_days: Option<u16>,
    /// Claimed requesting application label (defaults to `teamy-broker-cli`).
    #[facet(args::named)]
    pub requesting_app: Option<String>,
    /// Explicit 1Password account identifier; defaults to `signing-profile.json`.
    #[facet(args::named)]
    pub account: Option<String>,
    /// Explicit `op://...` reference for the Root CA PKCS#12/PFX base64; defaults to `signing-profile.json`.
    #[facet(args::named)]
    pub ca_pfx_ref: Option<String>,
    /// Explicit `op://...` reference for the Root CA PKCS#12/PFX passphrase; defaults to `signing-profile.json`.
    #[facet(args::named)]
    pub ca_passphrase_ref: Option<String>,
    /// Optional 64-hex expected Root CA certificate SHA-256; defaults to `signing-profile.json`.
    #[facet(args::named)]
    pub expected_ca_sha256: Option<String>,
    /// Explicit absolute configuration directory for resolving `signing-profile.json`.
    #[facet(args::named)]
    pub app_home: Option<String>,
}

impl SignTlsArgs {
    /// Validate CLI arguments and build a typed [`AppRequest::SignTls`] without contacting the broker.
    ///
    /// # Errors
    /// Rejects non-loopback CN/SANs, out-of-range validity days, identical or malformed paths,
    /// malformed SHA-256 pins, or relative `--app-home`.
    pub fn into_request(self) -> eyre::Result<AppRequest> {
        let cert_out = resolve_cli_path(&self.cert_out, "certificate output path")?;
        let key_out = resolve_cli_path(&self.key_out, "private key output path")?;
        eyre::ensure!(
            cert_out.file_name().is_some(),
            "certificate output path must include a filename"
        );
        eyre::ensure!(
            key_out.file_name().is_some(),
            "private key output path must include a filename"
        );
        eyre::ensure!(
            !cert_out
                .to_string_lossy()
                .eq_ignore_ascii_case(&key_out.to_string_lossy()),
            "certificate and private key output paths must be distinct"
        );

        eyre::ensure!(
            !self.target_app.is_empty()
                && self.target_app.len() <= 256
                && !self.target_app.chars().any(char::is_control),
            "target-app is invalid"
        );
        eyre::ensure!(
            !self.purpose.is_empty()
                && self.purpose.len() <= 1024
                && !self.purpose.chars().any(char::is_control),
            "purpose is invalid"
        );
        let requesting_app = self
            .requesting_app
            .unwrap_or_else(|| DEFAULT_REQUESTING_APP.to_owned());
        eyre::ensure!(
            !requesting_app.is_empty()
                && requesting_app.len() <= 256
                && !requesting_app.chars().any(char::is_control),
            "requesting-app is invalid"
        );

        let raw_cn = self
            .common_name
            .unwrap_or_else(|| DEFAULT_TLS_COMMON_NAME.to_owned());
        validate_loopback_common_name(&raw_cn)?;
        let common_name = raw_cn
            .parse::<IpAddr>()
            .map_or_else(|_| raw_cn.to_ascii_lowercase(), |ip| ip.to_string());

        let (dns_names, ip_addresses) = resolve_loopback_sans(self.dns, self.ip)?;

        let validity_days = self.validity_days.unwrap_or(DEFAULT_TLS_VALIDITY_DAYS);
        eyre::ensure!(
            (MIN_TLS_VALIDITY_DAYS..=MAX_TLS_VALIDITY_DAYS).contains(&validity_days),
            "validity-days must be between {MIN_TLS_VALIDITY_DAYS} and {MAX_TLS_VALIDITY_DAYS}"
        );

        if let Some(sha) = &self.expected_ca_sha256 {
            eyre::ensure!(
                sha.len() == 64 && sha.bytes().all(|b| b.is_ascii_hexdigit()),
                "expected-ca-sha256 must be 64 hexadecimal characters"
            );
        }

        let app_home = self
            .app_home
            .map(|raw| {
                let path = PathBuf::from(raw);
                eyre::ensure!(
                    path.is_absolute(),
                    "application home must be an absolute path"
                );
                Ok(AppHome(path))
            })
            .transpose()?;

        Ok(AppRequest::SignTls(Box::new(SignTlsCommandRequest {
            cert_out,
            key_out,
            target_app: self.target_app,
            purpose: self.purpose,
            common_name,
            dns_names,
            ip_addresses,
            validity_days,
            requesting_app,
            account: self.account,
            ca_pfx_secret_ref: self.ca_pfx_ref,
            ca_passphrase_secret_ref: self.ca_passphrase_ref,
            expected_ca_sha256: self.expected_ca_sha256,
            app_home,
        })))
    }
}

fn resolve_loopback_sans(
    dns: Vec<String>,
    ip: Vec<String>,
) -> eyre::Result<(Vec<String>, Vec<String>)> {
    let (dns_names, ip_addresses) = if dns.is_empty() && ip.is_empty() {
        (
            vec!["localhost".to_owned()],
            vec!["127.0.0.1".to_owned(), "::1".to_owned()],
        )
    } else {
        let mut dns_names = Vec::with_capacity(dns.len());
        let mut seen_dns = HashSet::with_capacity(dns.len());
        for raw_dns in dns {
            validate_loopback_dns(&raw_dns)?;
            let canonical = raw_dns.to_ascii_lowercase();
            if seen_dns.insert(canonical.clone()) {
                dns_names.push(canonical);
            }
        }
        let mut ip_addresses = Vec::with_capacity(ip.len());
        let mut seen_ips = HashSet::with_capacity(ip.len());
        for raw_ip in ip {
            let parsed = validate_loopback_ip(&raw_ip)?;
            if seen_ips.insert(parsed) {
                ip_addresses.push(parsed.to_string());
            }
        }
        (dns_names, ip_addresses)
    };

    let total_sans = dns_names.len().saturating_add(ip_addresses.len());
    eyre::ensure!(
        (1..=MAX_TLS_SANS).contains(&total_sans),
        "TLS certificate must specify between 1 and {MAX_TLS_SANS} loopback SANs"
    );
    Ok((dns_names, ip_addresses))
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
