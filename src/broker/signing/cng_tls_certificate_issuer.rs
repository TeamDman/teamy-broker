use super::TlsCertificateIssuer;
use super::base64_decode::decode_pfx_base64;
use super::cng_ca_signing_key::CngCaSigningKey;
use super::private_output_file::write_tls_cert_and_private_key;
use crate::protocol::SensitivityTier;
use crate::protocol::SignTlsRequest;
use crate::protocol::SignTlsResult;
use rcgen::CertificateParams;
use rcgen::DistinguishedName;
use rcgen::DnType;
use rcgen::ExtendedKeyUsagePurpose;
use rcgen::IsCa;
use rcgen::Issuer;
use rcgen::KeyPair;
use rcgen::KeyUsagePurpose;
use rcgen::PKCS_ECDSA_P256_SHA256;
use rcgen::SanType;
use rcgen::SerialNumber;
use rcgen::string::Ia5String;
use rustls::pki_types::CertificateDer;
use sha2::Digest;
use sha2::Sha256;
use std::net::IpAddr;
use std::path::Path;
use std::pin::Pin;
use std::ptr;
use std::str;
use time::Duration as TimeDuration;
use time::OffsetDateTime;
use time::UtcOffset;
use tokio::task;
use windows_sys::Win32::Security::Cryptography::BCRYPT_USE_SYSTEM_PREFERRED_RNG;
use windows_sys::Win32::Security::Cryptography::BCryptGenRandom;
use zeroize::Zeroizing;

const LEAF_ORGANIZATION: &str = "TeamDman";
const PEM_BEGIN_PREFIX: &str = "-----BEGIN ";
const PEM_END_PREFIX: &str = "-----END ";
const PEM_SUFFIX: &str = "-----";
const PEM_CERT_LABEL: &str = "CERTIFICATE";
const PEM_PKCS8_KEY_LABEL: &str = "PRIVATE KEY";
const PEM_LINE_WIDTH: usize = 64;

/// Production broker-side local TLS leaf certificate issuer backed by Windows CNG and `rcgen`.
///
/// Loads the Root CA PKCS#12/PFX strictly in memory (`PKCS12_NO_PERSIST_KEY`), verifies optional
/// SHA-256 pinning and `BasicConstraints(CA=true)`, generates a fresh ECDSA P-256 leaf keypair,
/// issues a loopback leaf certificate, writes chain PEM and user-private DACL-protected key PEM
/// atomically, and zeroizes all sensitive buffers immediately.
#[derive(Debug, Default, Clone, Copy)]
pub struct CngTlsCertificateIssuer;

impl TlsCertificateIssuer for CngTlsCertificateIssuer {
    fn issue<'a>(
        &'a self,
        request: &'a SignTlsRequest,
        ca_pfx_base64: &'a [u8],
        passphrase: &'a [u8],
    ) -> Pin<Box<dyn Future<Output = eyre::Result<SignTlsResult>> + Send + 'a>> {
        let request = request.clone();
        let pfx_b64 = Zeroizing::new(ca_pfx_base64.to_vec());
        let pass = Zeroizing::new(passphrase.to_vec());
        Box::pin(async move {
            task::spawn_blocking(move || issue_blocking(&request, &pfx_b64, &pass))
                .await
                .map_err(|_join| eyre::eyre!("TLS certificate issuance worker failed"))?
        })
    }
}

fn issue_blocking(
    request: &SignTlsRequest,
    ca_pfx_base64: &[u8],
    passphrase: &[u8],
) -> eyre::Result<SignTlsResult> {
    request.validate()?;

    let pfx_bytes = decode_pfx_base64(ca_pfx_base64)?;
    let raw_pass = str::from_utf8(passphrase)
        .map_err(|_redacted| eyre::eyre!("Root CA passphrase must be valid UTF-8"))?;
    let pass_trimmed = Zeroizing::new(raw_pass.trim_end_matches(['\r', '\n']).to_owned());
    eyre::ensure!(
        !pass_trimmed.is_empty() && !pass_trimmed.contains('\0'),
        "Root CA passphrase invalid"
    );

    let ca_key = CngCaSigningKey::from_pfx(
        &pfx_bytes,
        pass_trimmed.as_str(),
        request.expected_ca_sha256.as_deref(),
    )?;
    drop(pass_trimmed);
    drop(pfx_bytes);

    let ca_der = ca_key.ca_der().to_vec();
    let ca_thumbprint_sha256 = ca_key.ca_thumbprint_sha256().to_owned();
    let issuer = Issuer::from_ca_cert_der(&CertificateDer::from(ca_der.as_slice()), ca_key)
        .map_err(|_redacted| eyre::eyre!("failed to parse Root CA certificate for issuance"))?;

    let leaf_key = KeyPair::generate_for(&PKCS_ECDSA_P256_SHA256)
        .map_err(|_redacted| eyre::eyre!("failed to generate leaf ECDSA P-256 keypair"))?;
    let leaf_pkcs8_der = Zeroizing::new(leaf_key.serialize_der());

    let now_whole_secs = truncate_to_seconds(OffsetDateTime::now_utc());
    let not_before = now_whole_secs - TimeDuration::minutes(5);
    let not_after = now_whole_secs + TimeDuration::days(i64::from(request.validity_days));

    let normalized_cn = normalize_common_name(&request.common_name);
    let mut params = CertificateParams::default();
    params.distinguished_name = DistinguishedName::new();
    params
        .distinguished_name
        .push(DnType::CommonName, normalized_cn.clone());
    params
        .distinguished_name
        .push(DnType::OrganizationName, LEAF_ORGANIZATION);
    params.is_ca = IsCa::ExplicitNoCa;
    params.use_authority_key_identifier_extension = true;
    params.key_usages = vec![KeyUsagePurpose::DigitalSignature];
    params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
    params.not_before = not_before;
    params.not_after = not_after;
    params.serial_number = Some(random_positive_16_byte_serial()?);

    let mut sans = Vec::with_capacity(request.dns_names.len() + request.ip_addresses.len());
    for dns in &request.dns_names {
        let lower = dns.to_ascii_lowercase();
        let ia5 = Ia5String::try_from(lower)
            .map_err(|_redacted| eyre::eyre!("invalid DNS SAN encoding"))?;
        sans.push(SanType::DnsName(ia5));
    }
    for ip in &request.ip_addresses {
        let parsed: IpAddr = ip
            .parse()
            .map_err(|_redacted| eyre::eyre!("invalid IP SAN"))?;
        sans.push(SanType::IpAddress(parsed));
    }
    params.subject_alt_names = sans;

    let leaf_cert = params
        .signed_by(&leaf_key, &issuer)
        .map_err(|_redacted| eyre::eyre!("failed to sign local TLS leaf certificate"))?;
    drop(issuer);
    drop(leaf_key);

    let leaf_der = leaf_cert.der().as_ref();
    let leaf_thumbprint_sha256 = format!("{:X}", Sha256::digest(leaf_der));

    let leaf_cert_pem = encode_pem(PEM_CERT_LABEL, leaf_der);
    let ca_cert_pem = encode_pem(PEM_CERT_LABEL, &ca_der);
    let mut chain_pem = String::with_capacity(leaf_cert_pem.len() + ca_cert_pem.len());
    chain_pem.push_str(&leaf_cert_pem);
    chain_pem.push_str(&ca_cert_pem);

    let leaf_key_pem = encode_pem(PEM_PKCS8_KEY_LABEL, &leaf_pkcs8_der);
    drop(leaf_pkcs8_der);

    let write_result = write_tls_cert_and_private_key(
        Path::new(&request.cert_out_path),
        chain_pem.as_bytes(),
        Path::new(&request.key_out_path),
        leaf_key_pem.as_bytes(),
    );
    drop(leaf_key_pem);
    write_result?;

    Ok(SignTlsResult {
        cert_path: request.cert_out_path.clone(),
        key_path: request.key_out_path.clone(),
        leaf_thumbprint_sha256,
        ca_thumbprint_sha256,
        subject: format!("CN={normalized_cn}, O={LEAF_ORGANIZATION}"),
        sans: request.formatted_sans(),
        not_before_utc: format_utc_rfc3339(not_before),
        not_after_utc: format_utc_rfc3339(not_after),
        tier: SensitivityTier::LocalTlsCertificate,
    })
}

fn normalize_common_name(raw: &str) -> String {
    raw.parse::<IpAddr>()
        .map_or_else(|_| raw.to_ascii_lowercase(), |ip| ip.to_string())
}

fn truncate_to_seconds(dt: OffsetDateTime) -> OffsetDateTime {
    let nanos = i64::from(dt.nanosecond());
    dt - TimeDuration::nanoseconds(nanos)
}

fn format_utc_rfc3339(dt: OffsetDateTime) -> String {
    let utc = dt.to_offset(UtcOffset::UTC);
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
        utc.year(),
        u8::from(utc.month()),
        utc.day(),
        utc.hour(),
        utc.minute(),
        utc.second()
    )
}

fn random_positive_16_byte_serial() -> eyre::Result<SerialNumber> {
    let mut serial = [0_u8; 16];
    // SAFETY: `serial` is a writable 16-byte stack array for synchronous `BCryptGenRandom`.
    let status = unsafe {
        BCryptGenRandom(
            ptr::null_mut(),
            serial.as_mut_ptr(),
            u32::try_from(serial.len())?,
            BCRYPT_USE_SYSTEM_PREFERRED_RNG,
        )
    };
    eyre::ensure!(
        status == 0,
        "failed to generate random TLS certificate serial number"
    );
    // Clear MSB so ASN.1 INTEGER is strictly positive, and ensure top byte is non-zero
    // so full 16-byte serial encoding is preserved without leading-zero stripping.
    serial[0] = (serial[0] & 0x7F) | 0x01;
    Ok(SerialNumber::from_slice(&serial))
}

fn encode_pem(label: &str, der: &[u8]) -> Zeroizing<String> {
    let b64 = Zeroizing::new(encode_base64_standard(der));
    let mut out = Zeroizing::new(String::with_capacity(
        b64.len() + (b64.len() / PEM_LINE_WIDTH) + 64,
    ));
    out.push_str(PEM_BEGIN_PREFIX);
    out.push_str(label);
    out.push_str(PEM_SUFFIX);
    out.push('\n');
    for chunk in b64.as_bytes().chunks(PEM_LINE_WIDTH) {
        if let Ok(line) = str::from_utf8(chunk) {
            out.push_str(line);
            out.push('\n');
        }
    }
    out.push_str(PEM_END_PREFIX);
    out.push_str(label);
    out.push_str(PEM_SUFFIX);
    out.push('\n');
    out
}

fn encode_base64_standard(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    let (chunks, remainder) = input.as_chunks::<3>();
    for chunk in chunks {
        let n =
            (usize::from(chunk[0]) << 16) | (usize::from(chunk[1]) << 8) | usize::from(chunk[2]);
        out.push(char::from(TABLE[(n >> 18) & 0x3F]));
        out.push(char::from(TABLE[(n >> 12) & 0x3F]));
        out.push(char::from(TABLE[(n >> 6) & 0x3F]));
        out.push(char::from(TABLE[n & 0x3F]));
    }
    match remainder {
        [a] => {
            let n = usize::from(*a) << 16;
            out.push(char::from(TABLE[(n >> 18) & 0x3F]));
            out.push(char::from(TABLE[(n >> 12) & 0x3F]));
            out.push('=');
            out.push('=');
        }
        [a, b] => {
            let n = (usize::from(*a) << 16) | (usize::from(*b) << 8);
            out.push(char::from(TABLE[(n >> 18) & 0x3F]));
            out.push(char::from(TABLE[(n >> 12) & 0x3F]));
            out.push(char::from(TABLE[(n >> 6) & 0x3F]));
            out.push('=');
        }
        _ => {}
    }
    out
}

#[cfg(test)]
pub(crate) mod test_support {
    use super::encode_base64_standard;
    use crate::broker::signing::owned_cert_context::OwnedCertContext;
    use crate::broker::signing::owned_cert_store::OwnedCertStore;
    use crate::broker::signing::owned_ncrypt_key::OwnedNCryptKey;
    use rcgen::BasicConstraints;
    use rcgen::CertificateParams;
    use rcgen::DistinguishedName;
    use rcgen::DnType;
    use rcgen::IsCa;
    use rcgen::KeyPair;
    use rcgen::KeyUsagePurpose;
    use rcgen::PKCS_ECDSA_P384_SHA384;
    use sha2::Digest;
    use sha2::Sha256;
    use std::ptr;
    use time::Duration as TimeDuration;
    use time::OffsetDateTime;
    use windows_sys::Win32::Security::Cryptography::CERT_NCRYPT_KEY_HANDLE_PROP_ID;
    use windows_sys::Win32::Security::Cryptography::CERT_STORE_ADD_NEW;
    use windows_sys::Win32::Security::Cryptography::CERT_STORE_PROV_MEMORY;
    use windows_sys::Win32::Security::Cryptography::CRYPT_INTEGER_BLOB;
    use windows_sys::Win32::Security::Cryptography::CertAddEncodedCertificateToStore;
    use windows_sys::Win32::Security::Cryptography::CertOpenStore;
    use windows_sys::Win32::Security::Cryptography::CertSetCertificateContextProperty;
    use windows_sys::Win32::Security::Cryptography::EXPORT_PRIVATE_KEYS;
    use windows_sys::Win32::Security::Cryptography::MS_KEY_STORAGE_PROVIDER;
    use windows_sys::Win32::Security::Cryptography::NCRYPT_ALLOW_EXPORT_FLAG;
    use windows_sys::Win32::Security::Cryptography::NCRYPT_ALLOW_PLAINTEXT_EXPORT_FLAG;
    use windows_sys::Win32::Security::Cryptography::NCRYPT_EXPORT_POLICY_PROPERTY;
    use windows_sys::Win32::Security::Cryptography::NCRYPT_KEY_HANDLE;
    use windows_sys::Win32::Security::Cryptography::NCRYPT_PKCS8_PRIVATE_KEY_BLOB;
    use windows_sys::Win32::Security::Cryptography::NCRYPT_PROV_HANDLE;
    use windows_sys::Win32::Security::Cryptography::NCryptFreeObject;
    use windows_sys::Win32::Security::Cryptography::NCryptImportKey;
    use windows_sys::Win32::Security::Cryptography::NCryptOpenStorageProvider;
    use windows_sys::Win32::Security::Cryptography::NCryptSetProperty;
    use windows_sys::Win32::Security::Cryptography::PFXExportCertStoreEx;
    use windows_sys::Win32::Security::Cryptography::REPORT_NO_PRIVATE_KEY;
    use windows_sys::Win32::Security::Cryptography::REPORT_NOT_ABLE_TO_EXPORT_PRIVATE_KEY;
    use windows_sys::Win32::Security::Cryptography::X509_ASN_ENCODING;

    struct OwnedNCryptProvider(NCRYPT_PROV_HANDLE);

    impl Drop for OwnedNCryptProvider {
        fn drop(&mut self) {
            if self.0 != 0 {
                // SAFETY: `self.0` was opened by `NCryptOpenStorageProvider`.
                let _ = unsafe { NCryptFreeObject(self.0) };
                self.0 = 0;
            }
        }
    }

    pub(crate) struct SyntheticCaFixture {
        pub(crate) pfx_base64: String,
        pub(crate) passphrase: String,
        pub(crate) ca_der: Vec<u8>,
        pub(crate) ca_sha256: String,
    }

    /// Generate an authentic Windows CNG PKCS#12/PFX containing a synthetic ECDSA P-384 Root CA
    /// (or non-CA cert when `is_ca == false`) without persisting any OS key container.
    pub(crate) fn generate_synthetic_p384_pfx(
        common_name: &str,
        passphrase: &str,
        is_ca: bool,
    ) -> eyre::Result<SyntheticCaFixture> {
        let key = KeyPair::generate_for(&PKCS_ECDSA_P384_SHA384)?;
        let pkcs8_der = key.serialize_der();

        let mut params = CertificateParams::default();
        params.distinguished_name = DistinguishedName::new();
        params
            .distinguished_name
            .push(DnType::CommonName, common_name);
        params
            .distinguished_name
            .push(DnType::OrganizationName, "TeamySyntheticTest");
        let now = OffsetDateTime::now_utc();
        params.not_before = now - TimeDuration::hours(1);
        params.not_after = now + TimeDuration::days(3650);
        if is_ca {
            params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
            params.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
        } else {
            params.is_ca = IsCa::ExplicitNoCa;
            params.key_usages = vec![KeyUsagePurpose::DigitalSignature];
        }
        let cert = params.self_signed(&key)?;
        let ca_der = cert.der().as_ref().to_vec();
        let ca_sha256 = format!("{:X}", Sha256::digest(&ca_der));

        let mut raw_prov: NCRYPT_PROV_HANDLE = 0;
        // SAFETY: Opens Microsoft Software Key Storage Provider for ephemeral in-memory import.
        let prov_status =
            unsafe { NCryptOpenStorageProvider(&raw mut raw_prov, MS_KEY_STORAGE_PROVIDER, 0) };
        eyre::ensure!(prov_status == 0 && raw_prov != 0, "open KSP failed");
        let provider = OwnedNCryptProvider(raw_prov);

        let mut raw_key: NCRYPT_KEY_HANDLE = 0;
        // SAFETY: Imports ephemeral PKCS#8 private key into CNG without a persisted key name.
        let import_status = unsafe {
            NCryptImportKey(
                provider.0,
                0,
                NCRYPT_PKCS8_PRIVATE_KEY_BLOB,
                ptr::null(),
                &raw mut raw_key,
                pkcs8_der.as_ptr(),
                u32::try_from(pkcs8_der.len())?,
                0,
            )
        };
        eyre::ensure!(
            import_status == 0 && raw_key != 0,
            "import PKCS#8 into CNG failed"
        );
        let ncrypt_key = OwnedNCryptKey(raw_key);

        let export_policy =
            (NCRYPT_ALLOW_EXPORT_FLAG | NCRYPT_ALLOW_PLAINTEXT_EXPORT_FLAG).to_ne_bytes();
        // SAFETY: Marks the ephemeral test key exportable so `PFXExportCertStoreEx` can wrap it.
        let export_policy_status = unsafe {
            NCryptSetProperty(
                ncrypt_key.0,
                NCRYPT_EXPORT_POLICY_PROPERTY,
                export_policy.as_ptr(),
                u32::try_from(export_policy.len())?,
                0,
            )
        };
        eyre::ensure!(export_policy_status == 0, "set CNG export policy failed");

        let pfx_bytes = export_cert_and_key_to_pfx(&ca_der, ncrypt_key.0, passphrase)?;
        Ok(SyntheticCaFixture {
            pfx_base64: encode_base64_standard(&pfx_bytes),
            passphrase: passphrase.to_owned(),
            ca_der,
            ca_sha256,
        })
    }

    fn export_cert_and_key_to_pfx(
        ca_der: &[u8],
        ncrypt_key: NCRYPT_KEY_HANDLE,
        passphrase: &str,
    ) -> eyre::Result<Vec<u8>> {
        // SAFETY: Opens an ephemeral in-memory certificate store.
        let raw_store = unsafe { CertOpenStore(CERT_STORE_PROV_MEMORY, 0, 0, 0, ptr::null()) };
        eyre::ensure!(!raw_store.is_null(), "open memory cert store failed");
        let store = OwnedCertStore(raw_store);

        let mut raw_cert = ptr::null_mut();
        // SAFETY: Adds `ca_der` to our ephemeral memory cert store.
        let added = unsafe {
            CertAddEncodedCertificateToStore(
                store.0,
                X509_ASN_ENCODING,
                ca_der.as_ptr(),
                u32::try_from(ca_der.len())?,
                CERT_STORE_ADD_NEW,
                &raw mut raw_cert,
            )
        };
        eyre::ensure!(
            added != 0 && !raw_cert.is_null(),
            "add CA cert to store failed"
        );
        let cert_ctx = OwnedCertContext(raw_cert.cast_const());

        // SAFETY: Attaches ephemeral CNG key handle to the in-memory certificate context.
        // Per Win32 `CertSetCertificateContextProperty`, `CERT_NCRYPT_KEY_HANDLE_PROP_ID`
        // expects the `NCRYPT_KEY_HANDLE` value itself as `pvData`.
        let attached = unsafe {
            CertSetCertificateContextProperty(
                cert_ctx.0,
                CERT_NCRYPT_KEY_HANDLE_PROP_ID,
                0,
                ptr::without_provenance(ncrypt_key),
            )
        };
        eyre::ensure!(attached != 0, "attach CNG key handle to cert failed");

        let wide_pass: Vec<u16> = passphrase.encode_utf16().chain(Some(0)).collect();
        let mut pfx_blob = CRYPT_INTEGER_BLOB {
            cbData: 0,
            pbData: ptr::null_mut(),
        };
        let export_flags =
            EXPORT_PRIVATE_KEYS | REPORT_NO_PRIVATE_KEY | REPORT_NOT_ABLE_TO_EXPORT_PRIVATE_KEY;
        // SAFETY: Size query for `PFXExportCertStoreEx`.
        let sized = unsafe {
            PFXExportCertStoreEx(
                store.0,
                &raw mut pfx_blob,
                wide_pass.as_ptr(),
                ptr::null(),
                export_flags,
            )
        };
        eyre::ensure!(
            sized != 0 && pfx_blob.cbData > 0,
            "PFX export size query failed"
        );

        let mut pfx_bytes = vec![0_u8; pfx_blob.cbData as usize];
        pfx_blob.pbData = pfx_bytes.as_mut_ptr();
        // SAFETY: Exports encrypted PKCS#12/PFX bytes into `pfx_bytes`.
        let exported = unsafe {
            PFXExportCertStoreEx(
                store.0,
                &raw mut pfx_blob,
                wide_pass.as_ptr(),
                ptr::null(),
                export_flags,
            )
        };
        eyre::ensure!(exported != 0, "PFX export failed");
        pfx_bytes.truncate(pfx_blob.cbData as usize);
        Ok(pfx_bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::generate_synthetic_p384_pfx;
    use super::*;
    use crate::broker::signing::base64_decode::decode_base64_no_wrap;
    use crate::broker::signing::owned_cert_context::OwnedCertContext;
    use crate::platform::identity;
    use rustls::ServerConfig;
    use rustls::crypto::ring;
    use rustls::pki_types::PrivatePkcs8KeyDer;
    use std::env;
    use std::fs;
    use std::os::windows::ffi::OsStrExt;
    use std::path::PathBuf;
    use std::slice;
    use std::sync::Arc;
    use uuid::Uuid;
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Authorization::ConvertSecurityDescriptorToStringSecurityDescriptorW;
    use windows_sys::Win32::Security::Authorization::GetNamedSecurityInfoW;
    use windows_sys::Win32::Security::Authorization::SE_FILE_OBJECT;
    use windows_sys::Win32::Security::Cryptography::CERT_STORE_SIGNATURE_FLAG;
    use windows_sys::Win32::Security::Cryptography::CERT_STORE_TIME_VALIDITY_FLAG;
    use windows_sys::Win32::Security::Cryptography::CertCreateCertificateContext;
    use windows_sys::Win32::Security::Cryptography::CertVerifySubjectCertificateContext;
    use windows_sys::Win32::Security::Cryptography::X509_ASN_ENCODING;
    use windows_sys::Win32::Security::DACL_SECURITY_INFORMATION;

    struct TempDirGuard(PathBuf);

    impl TempDirGuard {
        fn new(label: &str) -> Self {
            let dir = env::temp_dir().join(format!("teamy-tls-issue-{label}-{}", Uuid::new_v4()));
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn decode_pem_blocks(pem: &str, expected_label: &str) -> Vec<Vec<u8>> {
        let begin = format!("{PEM_BEGIN_PREFIX}{expected_label}{PEM_SUFFIX}");
        let end = format!("{PEM_END_PREFIX}{expected_label}{PEM_SUFFIX}");
        let mut blocks = Vec::new();
        let mut current: Option<String> = None;
        for line in pem.lines() {
            let trimmed = line.trim();
            if trimmed == begin {
                assert!(current.is_none(), "nested PEM header");
                current = Some(String::new());
            } else if trimmed == end {
                let b64 = current.take().expect("PEM footer without header");
                blocks.push(decode_base64_no_wrap(&b64, 64 * 1024).unwrap());
            } else if let Some(buf) = current.as_mut() {
                buf.push_str(trimmed);
            }
        }
        assert!(current.is_none(), "unterminated PEM block");
        blocks
    }

    fn read_dacl_sddl(path: &Path) -> String {
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        let mut sd = ptr::null_mut();
        // SAFETY: queries DACL security descriptor of our live test file.
        let status = unsafe {
            GetNamedSecurityInfoW(
                wide.as_ptr(),
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION,
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null_mut(),
                &raw mut sd,
            )
        };
        assert_eq!(status, 0);
        let mut text = ptr::null_mut();
        let mut len = 0_u32;
        // SAFETY: converts our returned security descriptor to SDDL string.
        let ok = unsafe {
            ConvertSecurityDescriptorToStringSecurityDescriptorW(
                sd,
                1,
                DACL_SECURITY_INFORMATION,
                &raw mut text,
                &raw mut len,
            )
        };
        assert_ne!(ok, 0);
        // SAFETY: `text` has `len` UTF-16 code units excluding trailing NUL.
        let sddl = String::from_utf16(unsafe { slice::from_raw_parts(text, len as usize) })
            .unwrap()
            .trim_end_matches('\0')
            .to_owned();
        // SAFETY: frees Win32-allocated SDDL string.
        unsafe { LocalFree(text.cast()) };
        // SAFETY: frees Win32-allocated security descriptor.
        unsafe { LocalFree(sd) };
        sddl
    }

    fn verify_leaf_signed_by_ca(leaf_der: &[u8], ca_der: &[u8]) {
        // SAFETY: Creates Crypt32 cert context for leaf DER.
        let leaf_raw = unsafe {
            CertCreateCertificateContext(
                X509_ASN_ENCODING,
                leaf_der.as_ptr(),
                u32::try_from(leaf_der.len()).unwrap(),
            )
        };
        assert!(!leaf_raw.is_null());
        let leaf = OwnedCertContext(leaf_raw.cast_const());

        // SAFETY: Creates Crypt32 cert context for CA DER.
        let ca_raw = unsafe {
            CertCreateCertificateContext(
                X509_ASN_ENCODING,
                ca_der.as_ptr(),
                u32::try_from(ca_der.len()).unwrap(),
            )
        };
        assert!(!ca_raw.is_null());
        let ca = OwnedCertContext(ca_raw.cast_const());

        let mut flags = CERT_STORE_SIGNATURE_FLAG | CERT_STORE_TIME_VALIDITY_FLAG;
        // SAFETY: Verifies cryptographic signature and validity window of leaf against CA.
        let ok = unsafe { CertVerifySubjectCertificateContext(leaf.0, ca.0, &raw mut flags) };
        assert_ne!(ok, 0, "CertVerifySubjectCertificateContext call failed");
        assert_eq!(
            flags, 0,
            "Leaf certificate signature or validity verification failed (remaining flags={flags:#x})"
        );
    }

    fn assert_user_private_dacl(path: &Path, sid: &str) {
        let sddl = read_dacl_sddl(path);
        assert!(
            sddl.starts_with("D:P("),
            "expected protected DACL on {}: {sddl}",
            path.display()
        );
        assert!(
            sddl.contains(sid),
            "expected current user SID in DACL on {}: {sddl}",
            path.display()
        );
        assert!(
            !sddl.contains("WD") && !sddl.contains("BU"),
            "DACL must not grant Everyone/Users on {}: {sddl}",
            path.display()
        );
    }

    fn assert_leaf_extensions(leaf_der_bytes: &[u8]) {
        let leaf_ascii = String::from_utf8_lossy(leaf_der_bytes);
        assert!(leaf_ascii.contains("localhost") && leaf_ascii.contains("TeamDman"));
        let server_auth_oid = [0x06, 0x08, 0x2b, 0x06, 0x01, 0x05, 0x05, 0x07, 0x03, 0x01];
        assert!(
            leaf_der_bytes
                .windows(server_auth_oid.len())
                .any(|w| w == server_auth_oid),
            "leaf cert must carry ServerAuth EKU OID"
        );
        let ipv4_san = [0x87, 0x04, 127, 0, 0, 1];
        let ipv6_san = [0x87, 0x10, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1];
        assert!(
            leaf_der_bytes
                .windows(ipv4_san.len())
                .any(|w| w == ipv4_san)
        );
        assert!(
            leaf_der_bytes
                .windows(ipv6_san.len())
                .any(|w| w == ipv6_san)
        );
    }

    #[tokio::test]
    async fn issues_ecdsa_p256_leaf_from_p384_root_ca_with_full_chain_dacl_and_rustls_verification()
    -> eyre::Result<()> {
        let ca =
            generate_synthetic_p384_pfx("Teamy Synthetic Test Root CA", "synthetic-ca-pw", true)?;
        let temp = TempDirGuard::new("p384");
        let nested_dir = temp.0.join("tls-out");
        let cert_out = nested_dir.join("localhost.crt");
        let key_out = nested_dir.join("localhost.key");

        let request = SignTlsRequest {
            account: "synthetic-account".into(),
            ca_pfx_secret_ref: "op://Synthetic/RootCA/pfx_base64".into(),
            ca_passphrase_secret_ref: "op://Synthetic/RootCA/pfx_passphrase".into(),
            expected_ca_sha256: Some(ca.ca_sha256.clone()),
            cert_out_path: cert_out.to_string_lossy().into_owned(),
            key_out_path: key_out.to_string_lossy().into_owned(),
            common_name: "localhost".into(),
            dns_names: vec!["localhost".into()],
            ip_addresses: vec!["127.0.0.1".into(), "::1".into()],
            validity_days: 395,
            target_app: "teamy-downloader".into(),
            purpose: "Issue synthetic local TLS cert".into(),
            requesting_app: "teamy-broker-test".into(),
        };

        let result = CngTlsCertificateIssuer
            .issue(&request, ca.pfx_base64.as_bytes(), ca.passphrase.as_bytes())
            .await?;

        assert_eq!(result.tier, SensitivityTier::LocalTlsCertificate);
        assert_eq!(result.ca_thumbprint_sha256, ca.ca_sha256);
        assert_eq!(result.subject, "CN=localhost, O=TeamDman");
        assert_eq!(result.sans, vec!["DNS:localhost", "IP:127.0.0.1", "IP:::1"]);
        assert!(result.not_before_utc.ends_with('Z') && result.not_after_utc.ends_with('Z'));

        let cert_ders = decode_pem_blocks(&fs::read_to_string(&cert_out)?, PEM_CERT_LABEL);
        assert_eq!(cert_ders.len(), 2, "chain PEM must contain leaf + Root CA");
        assert_eq!(cert_ders[1], ca.ca_der);
        assert_eq!(
            format!("{:X}", Sha256::digest(&cert_ders[0])),
            result.leaf_thumbprint_sha256
        );
        verify_leaf_signed_by_ca(&cert_ders[0], &ca.ca_der);
        assert_leaf_extensions(&cert_ders[0]);

        let key_ders = decode_pem_blocks(&fs::read_to_string(&key_out)?, PEM_PKCS8_KEY_LABEL);
        assert_eq!(key_ders.len(), 1);
        assert_eq!(
            KeyPair::try_from(key_ders[0].as_slice())?.algorithm(),
            &PKCS_ECDSA_P256_SHA256
        );
        let chain: Vec<CertificateDer<'static>> = cert_ders
            .iter()
            .cloned()
            .map(CertificateDer::from)
            .collect();
        let _server_config =
            ServerConfig::builder_with_provider(Arc::new(ring::default_provider()))
                .with_safe_default_protocol_versions()?
                .with_no_client_auth()
                .with_single_cert(chain, PrivatePkcs8KeyDer::from(key_ders[0].clone()).into())
                .expect("rustls ServerConfig must accept leaf chain and matching PKCS#8 key");

        let sid = identity::sid()?;
        assert_user_private_dacl(&nested_dir, &sid);
        assert_user_private_dacl(&key_out, &sid);

        let _reissued = CngTlsCertificateIssuer
            .issue(&request, ca.pfx_base64.as_bytes(), ca.passphrase.as_bytes())
            .await?;
        assert_user_private_dacl(&key_out, &sid);
        Ok(())
    }

    #[tokio::test]
    async fn rejects_ca_sha256_mismatch_wrong_passphrase_and_non_ca_pfx() -> eyre::Result<()> {
        let ca =
            generate_synthetic_p384_pfx("Teamy Synthetic Test Root CA", "synthetic-ca-pw", true)?;
        let non_ca =
            generate_synthetic_p384_pfx("Teamy Synthetic Non-CA Leaf", "synthetic-ca-pw", false)?;
        let temp = TempDirGuard::new("reject");
        let cert_out = temp.0.join("localhost.crt");
        let key_out = temp.0.join("localhost.key");

        let base_req = SignTlsRequest {
            account: "synthetic-account".into(),
            ca_pfx_secret_ref: "op://Synthetic/RootCA/pfx_base64".into(),
            ca_passphrase_secret_ref: "op://Synthetic/RootCA/pfx_passphrase".into(),
            expected_ca_sha256: Some("0".repeat(64)),
            cert_out_path: cert_out.to_string_lossy().into_owned(),
            key_out_path: key_out.to_string_lossy().into_owned(),
            common_name: "localhost".into(),
            dns_names: vec!["localhost".into()],
            ip_addresses: vec!["127.0.0.1".into()],
            validity_days: 395,
            target_app: "teamy-downloader".into(),
            purpose: "Verify fail-closed Root CA checks".into(),
            requesting_app: "teamy-broker-test".into(),
        };

        // 1. Mismatched expected_ca_sha256 fails closed without writing outputs.
        let mismatch = CngTlsCertificateIssuer
            .issue(
                &base_req,
                ca.pfx_base64.as_bytes(),
                ca.passphrase.as_bytes(),
            )
            .await
            .unwrap_err();
        assert!(
            mismatch.to_string().contains("SHA-256 mismatch"),
            "{mismatch}"
        );
        assert!(!cert_out.exists() && !key_out.exists());

        // 2. Wrong passphrase fails closed without writing outputs.
        let matching_pin_req = SignTlsRequest {
            expected_ca_sha256: Some(ca.ca_sha256.clone()),
            ..base_req.clone()
        };
        let _wrong_pw = CngTlsCertificateIssuer
            .issue(
                &matching_pin_req,
                ca.pfx_base64.as_bytes(),
                b"wrong-passphrase",
            )
            .await
            .unwrap_err();
        assert!(!cert_out.exists() && !key_out.exists());

        // 3. Non-CA certificate (BasicConstraints CA=false) fails closed!
        let non_ca_req = SignTlsRequest {
            expected_ca_sha256: Some(non_ca.ca_sha256.clone()),
            ..base_req
        };
        let non_ca_err = CngTlsCertificateIssuer
            .issue(
                &non_ca_req,
                non_ca.pfx_base64.as_bytes(),
                non_ca.passphrase.as_bytes(),
            )
            .await
            .unwrap_err();
        assert!(
            non_ca_err.to_string().contains("BasicConstraints"),
            "{non_ca_err}"
        );
        assert!(!cert_out.exists() && !key_out.exists());
        Ok(())
    }
}
