use super::owned_cert_context::OwnedCertContext;
use super::owned_cert_store::OwnedCertStore;
use super::owned_ncrypt_key::OwnedNCryptKey;
use rcgen::Error as RcgenError;
use rcgen::PKCS_ECDSA_P256_SHA256;
use rcgen::PKCS_ECDSA_P384_SHA384;
use rcgen::PKCS_RSA_SHA256;
use rcgen::PublicKeyData;
use rcgen::SignatureAlgorithm;
use rcgen::SigningKey;
use sha2::Digest;
use sha2::Sha256;
use sha2::Sha384;
use std::ffi::CStr;
use std::fmt;
use std::iter;
use std::mem;
use std::ptr;
use std::slice;
use windows_sys::Win32::Security::Cryptography::BCRYPT_PKCS1_PADDING_INFO;
use windows_sys::Win32::Security::Cryptography::BCRYPT_SHA256_ALGORITHM;
use windows_sys::Win32::Security::Cryptography::CERT_BASIC_CONSTRAINTS2_INFO;
use windows_sys::Win32::Security::Cryptography::CERT_CONTEXT;
use windows_sys::Win32::Security::Cryptography::CERT_INFO;
use windows_sys::Win32::Security::Cryptography::CERT_NCRYPT_KEY_SPEC;
use windows_sys::Win32::Security::Cryptography::CRYPT_ACQUIRE_CACHE_FLAG;
use windows_sys::Win32::Security::Cryptography::CRYPT_ACQUIRE_ONLY_NCRYPT_KEY_FLAG;
use windows_sys::Win32::Security::Cryptography::CRYPT_ACQUIRE_SILENT_FLAG;
use windows_sys::Win32::Security::Cryptography::CRYPT_INTEGER_BLOB;
use windows_sys::Win32::Security::Cryptography::CertEnumCertificatesInStore;
use windows_sys::Win32::Security::Cryptography::CertFindExtension;
use windows_sys::Win32::Security::Cryptography::CryptAcquireCertificatePrivateKey;
use windows_sys::Win32::Security::Cryptography::CryptDecodeObjectEx;
use windows_sys::Win32::Security::Cryptography::HCERTSTORE;
use windows_sys::Win32::Security::Cryptography::NCRYPT_ALGORITHM_PROPERTY;
use windows_sys::Win32::Security::Cryptography::NCRYPT_KEY_HANDLE;
use windows_sys::Win32::Security::Cryptography::NCRYPT_LENGTH_PROPERTY;
use windows_sys::Win32::Security::Cryptography::NCRYPT_PAD_PKCS1_FLAG;
use windows_sys::Win32::Security::Cryptography::NCryptGetProperty;
use windows_sys::Win32::Security::Cryptography::NCryptSignHash;
use windows_sys::Win32::Security::Cryptography::PFXImportCertStore;
use windows_sys::Win32::Security::Cryptography::PKCS12_ALWAYS_CNG_KSP;
use windows_sys::Win32::Security::Cryptography::PKCS12_IMPORT_SILENT;
use windows_sys::Win32::Security::Cryptography::PKCS12_NO_PERSIST_KEY;
use windows_sys::Win32::Security::Cryptography::X509_ASN_ENCODING;
use windows_sys::Win32::Security::Cryptography::X509_BASIC_CONSTRAINTS2;
use windows_sys::Win32::Security::Cryptography::szOID_BASIC_CONSTRAINTS2;
use windows_sys::Win32::Security::Cryptography::szOID_ECC_PUBLIC_KEY;
use windows_sys::Win32::Security::Cryptography::szOID_RSA_RSA;
use windows_sys::core::PCWSTR;
use zeroize::Zeroizing;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CngCaKeyKind {
    EcdsaP256,
    EcdsaP384,
    RsaSha256,
}

/// Ephemeral in-memory Root CA signing key loaded via Windows CNG `PFXImportCertStore`
/// (`PKCS12_NO_PERSIST_KEY`).
///
/// The Root CA private key is never persisted to disk and never exported into plaintext Rust heap
/// memory; signatures are computed directly inside CNG via `NCryptSignHash` and the ephemeral key
/// handle and memory store are destroyed on drop.
pub(super) struct CngCaSigningKey {
    // Field drop order is significant: owned CNG key drops before cert context, which drops before store.
    _owned_key: Option<OwnedNCryptKey>,
    _cert: OwnedCertContext,
    _store: OwnedCertStore,
    raw_key: NCRYPT_KEY_HANDLE,
    ca_der: Vec<u8>,
    ca_thumbprint_sha256: String,
    public_key_bytes: Vec<u8>,
    alg: &'static SignatureAlgorithm,
    kind: CngCaKeyKind,
}

impl fmt::Debug for CngCaSigningKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CngCaSigningKey")
            .field("ca_thumbprint_sha256", &self.ca_thumbprint_sha256)
            .field("kind", &self.kind)
            .finish_non_exhaustive()
    }
}

impl CngCaSigningKey {
    /// Import an in-memory PKCS#12/PFX Root CA bundle, verify optional SHA-256 pinning and
    /// `BasicConstraints(CA=true)`, and bind its ephemeral CNG private key for signing.
    ///
    /// # Errors
    /// Fails if the PFX or passphrase is invalid, no CA certificate with a CNG private key is
    /// present, `expected_ca_sha256` does not match, `BasicConstraints(CA=true)` is absent/false,
    /// or the CA key algorithm is unsupported.
    pub(super) fn from_pfx(
        pfx_bytes: &[u8],
        passphrase: &str,
        expected_ca_sha256: Option<&str>,
    ) -> eyre::Result<Self> {
        eyre::ensure!(!pfx_bytes.is_empty(), "Root CA PFX payload is empty");
        eyre::ensure!(
            !passphrase.contains('\0'),
            "Root CA PFX passphrase contains NUL"
        );

        let mut pfx_copy = Zeroizing::new(pfx_bytes.to_vec());
        let wide_pass = Zeroizing::new(
            passphrase
                .encode_utf16()
                .chain(iter::once(0_u16))
                .collect::<Vec<u16>>(),
        );
        let blob = CRYPT_INTEGER_BLOB {
            cbData: u32::try_from(pfx_copy.len())?,
            pbData: pfx_copy.as_mut_ptr(),
        };

        // SAFETY: `blob` points to live `pfx_copy` and `wide_pass` is NUL-terminated UTF-16.
        // `PKCS12_NO_PERSIST_KEY | PKCS12_ALWAYS_CNG_KSP | PKCS12_IMPORT_SILENT` keeps imported
        // private key material strictly ephemeral in CNG memory with no UI prompts.
        let raw_store = unsafe {
            PFXImportCertStore(
                &raw const blob,
                wide_pass.as_ptr(),
                PKCS12_NO_PERSIST_KEY | PKCS12_ALWAYS_CNG_KSP | PKCS12_IMPORT_SILENT,
            )
        };
        drop(wide_pass);
        drop(pfx_copy);
        eyre::ensure!(
            !raw_store.is_null(),
            "failed to import Root CA PFX into ephemeral CNG store"
        );
        let store = OwnedCertStore(raw_store);

        let (cert, raw_key, owned_key) = find_private_key_cert(store.0)?;
        let (ca_der, ca_thumbprint_sha256, public_key_bytes) =
            validate_ca_certificate(cert.0, expected_ca_sha256)?;
        let (kind, alg) = detect_ca_key_kind(cert.0, raw_key)?;

        Ok(Self {
            _owned_key: owned_key,
            _cert: cert,
            _store: store,
            raw_key,
            ca_der,
            ca_thumbprint_sha256,
            public_key_bytes,
            alg,
            kind,
        })
    }

    #[must_use]
    pub(super) fn ca_der(&self) -> &[u8] {
        &self.ca_der
    }

    #[must_use]
    pub(super) fn ca_thumbprint_sha256(&self) -> &str {
        &self.ca_thumbprint_sha256
    }

    fn sign_digest_cng(&self, digest: &[u8]) -> eyre::Result<Vec<u8>> {
        let padding_info = BCRYPT_PKCS1_PADDING_INFO {
            pszAlgId: BCRYPT_SHA256_ALGORITHM,
        };
        let (padding_ptr, flags) = match self.kind {
            CngCaKeyKind::EcdsaP256 | CngCaKeyKind::EcdsaP384 => (ptr::null(), 0_u32),
            CngCaKeyKind::RsaSha256 => ((&raw const padding_info).cast(), NCRYPT_PAD_PKCS1_FLAG),
        };
        let digest_len = u32::try_from(digest.len())?;

        let mut sig_len = 0_u32;
        // SAFETY: Querying signature byte length from our live CNG key handle.
        let size_status = unsafe {
            NCryptSignHash(
                self.raw_key,
                padding_ptr,
                digest.as_ptr(),
                digest_len,
                ptr::null_mut(),
                0,
                &raw mut sig_len,
                flags,
            )
        };
        eyre::ensure!(
            size_status == 0 && sig_len > 0 && sig_len <= 1024,
            "CNG Root CA signature size query failed"
        );

        let mut sig = vec![0_u8; sig_len as usize];
        let mut written = 0_u32;
        // SAFETY: `sig` has `sig_len` writable bytes for synchronous `NCryptSignHash`.
        let sign_status = unsafe {
            NCryptSignHash(
                self.raw_key,
                padding_ptr,
                digest.as_ptr(),
                digest_len,
                sig.as_mut_ptr(),
                sig_len,
                &raw mut written,
                flags,
            )
        };
        eyre::ensure!(
            sign_status == 0 && written > 0 && (written as usize) <= sig.len(),
            "CNG Root CA signing failed"
        );
        sig.truncate(written as usize);
        Ok(sig)
    }
}

impl PublicKeyData for CngCaSigningKey {
    fn der_bytes(&self) -> &[u8] {
        &self.public_key_bytes
    }

    fn algorithm(&self) -> &'static SignatureAlgorithm {
        self.alg
    }
}

impl SigningKey for CngCaSigningKey {
    fn sign(&self, msg: &[u8]) -> Result<Vec<u8>, RcgenError> {
        match self.kind {
            CngCaKeyKind::EcdsaP256 => {
                let digest = Sha256::digest(msg);
                let Ok(raw) = self.sign_digest_cng(&digest) else {
                    return Err(RcgenError::RemoteKeyError);
                };
                encode_ecdsa_der_signature(&raw, 32).or(Err(RcgenError::RemoteKeyError))
            }
            CngCaKeyKind::EcdsaP384 => {
                let digest = Sha384::digest(msg);
                let Ok(raw) = self.sign_digest_cng(&digest) else {
                    return Err(RcgenError::RemoteKeyError);
                };
                encode_ecdsa_der_signature(&raw, 48).or(Err(RcgenError::RemoteKeyError))
            }
            CngCaKeyKind::RsaSha256 => {
                let digest = Sha256::digest(msg);
                self.sign_digest_cng(&digest)
                    .or(Err(RcgenError::RemoteKeyError))
            }
        }
    }
}

fn find_private_key_cert(
    store: HCERTSTORE,
) -> eyre::Result<(OwnedCertContext, NCRYPT_KEY_HANDLE, Option<OwnedNCryptKey>)> {
    let mut prev: *const CERT_CONTEXT = ptr::null();
    loop {
        // SAFETY: `store` is a live `HCERTSTORE` and `prev` is null or the previous enumeration handle.
        let next = unsafe { CertEnumCertificatesInStore(store, prev) };
        if next.is_null() {
            break;
        }
        prev = next.cast_const();

        let mut key_handle = 0_usize;
        let mut key_spec = 0_u32;
        let mut caller_free = 0_i32;
        // SAFETY: Queries cached ephemeral CNG private key associated with live certificate `next`.
        let ok = unsafe {
            CryptAcquireCertificatePrivateKey(
                next.cast_const(),
                CRYPT_ACQUIRE_CACHE_FLAG
                    | CRYPT_ACQUIRE_ONLY_NCRYPT_KEY_FLAG
                    | CRYPT_ACQUIRE_SILENT_FLAG,
                ptr::null(),
                &raw mut key_handle,
                &raw mut key_spec,
                &raw mut caller_free,
            )
        };
        if ok != 0 && key_spec == CERT_NCRYPT_KEY_SPEC && key_handle != 0 {
            // Lazy `.then` is essential: eager `.then_some` would construct and immediately drop
            // `OwnedNCryptKey`, calling `NCryptFreeObject` on a handle still owned by `next`.
            let owned_key = (caller_free != 0).then(|| OwnedNCryptKey(key_handle));
            // `CertEnumCertificatesInStore` transferred ownership of `next` to us when we exit
            // the enumeration loop without passing `next` back to another call.
            return Ok((OwnedCertContext(next.cast_const()), key_handle, owned_key));
        }
    }
    Err(eyre::eyre!(
        "Root CA PFX did not contain a certificate with an accessible CNG private key"
    ))
}

fn validate_ca_certificate(
    cert: *const CERT_CONTEXT,
    expected_ca_sha256: Option<&str>,
) -> eyre::Result<(Vec<u8>, String, Vec<u8>)> {
    // SAFETY: `cert` is a live non-null `CERT_CONTEXT` owned by `OwnedCertContext`.
    let cert_ref = unsafe { &*cert };
    eyre::ensure!(
        !cert_ref.pbCertEncoded.is_null() && cert_ref.cbCertEncoded > 0,
        "Root CA certificate DER bytes unavailable"
    );
    // SAFETY: `pbCertEncoded` points to `cbCertEncoded` valid DER bytes for `cert`'s lifetime.
    let ca_der = unsafe {
        slice::from_raw_parts(cert_ref.pbCertEncoded, cert_ref.cbCertEncoded as usize).to_vec()
    };
    let ca_thumbprint_sha256 = format!("{:X}", Sha256::digest(&ca_der));
    if let Some(expected) = expected_ca_sha256 {
        eyre::ensure!(
            ca_thumbprint_sha256.eq_ignore_ascii_case(expected),
            "Root CA certificate SHA-256 mismatch"
        );
    }

    eyre::ensure!(!cert_ref.pCertInfo.is_null(), "Root CA CERT_INFO missing");
    // SAFETY: `pCertInfo` is a valid non-null `CERT_INFO` owned by `cert`.
    let cert_info = unsafe { &*cert_ref.pCertInfo };
    verify_ca_basic_constraints(cert_info)?;

    let pub_key = &cert_info.SubjectPublicKeyInfo.PublicKey;
    eyre::ensure!(
        !pub_key.pbData.is_null() && pub_key.cbData > 0 && pub_key.cUnusedBits == 0,
        "Root CA SubjectPublicKeyInfo public key bytes unavailable"
    );
    // SAFETY: `pub_key.pbData` points to `pub_key.cbData` valid bytes for `cert`'s lifetime.
    let public_key_bytes =
        unsafe { slice::from_raw_parts(pub_key.pbData, pub_key.cbData as usize).to_vec() };

    Ok((ca_der, ca_thumbprint_sha256, public_key_bytes))
}

fn verify_ca_basic_constraints(cert_info: &CERT_INFO) -> eyre::Result<()> {
    eyre::ensure!(
        !cert_info.rgExtension.is_null() && cert_info.cExtension > 0,
        "Root CA certificate has no X.509 extensions"
    );
    // SAFETY: `rgExtension` points to `cExtension` extensions inside the live `CERT_INFO`.
    let ext = unsafe {
        CertFindExtension(
            szOID_BASIC_CONSTRAINTS2,
            cert_info.cExtension,
            cert_info.rgExtension,
        )
    };
    eyre::ensure!(
        !ext.is_null(),
        "Root CA certificate is missing BasicConstraints extension"
    );
    // SAFETY: `ext` is a valid pointer inside `cert_info.rgExtension`.
    let ext_ref = unsafe { &*ext };
    eyre::ensure!(
        !ext_ref.Value.pbData.is_null() && ext_ref.Value.cbData > 0,
        "Root CA BasicConstraints extension value is empty"
    );

    let mut decoded_len = 0_u32;
    // SAFETY: Size query for `X509_BASIC_CONSTRAINTS2` decoding.
    let sized = unsafe {
        CryptDecodeObjectEx(
            X509_ASN_ENCODING,
            X509_BASIC_CONSTRAINTS2,
            ext_ref.Value.pbData,
            ext_ref.Value.cbData,
            0,
            ptr::null(),
            ptr::null_mut(),
            &raw mut decoded_len,
        )
    };
    eyre::ensure!(
        sized != 0
            && usize::try_from(decoded_len)? >= mem::size_of::<CERT_BASIC_CONSTRAINTS2_INFO>(),
        "failed to decode Root CA BasicConstraints extension"
    );

    let word_len = (decoded_len as usize).div_ceil(mem::size_of::<u64>());
    let mut aligned = vec![0_u64; word_len];
    let mut actual_len = decoded_len;
    // SAFETY: `aligned` is 8-byte aligned and at least `decoded_len` bytes long.
    let decoded = unsafe {
        CryptDecodeObjectEx(
            X509_ASN_ENCODING,
            X509_BASIC_CONSTRAINTS2,
            ext_ref.Value.pbData,
            ext_ref.Value.cbData,
            0,
            ptr::null(),
            aligned.as_mut_ptr().cast(),
            &raw mut actual_len,
        )
    };
    eyre::ensure!(
        decoded != 0,
        "failed to read Root CA BasicConstraints extension"
    );
    // SAFETY: `CryptDecodeObjectEx` wrote a valid `CERT_BASIC_CONSTRAINTS2_INFO` at `aligned`.
    let constraints = unsafe { &*aligned.as_ptr().cast::<CERT_BASIC_CONSTRAINTS2_INFO>() };
    eyre::ensure!(
        constraints.fCA != 0,
        "Root CA certificate BasicConstraints must assert CA=true"
    );
    Ok(())
}

fn detect_ca_key_kind(
    cert: *const CERT_CONTEXT,
    raw_key: NCRYPT_KEY_HANDLE,
) -> eyre::Result<(CngCaKeyKind, &'static SignatureAlgorithm)> {
    let alg_name = query_ncrypt_string_property(raw_key, NCRYPT_ALGORITHM_PROPERTY)?;
    let key_bits = query_ncrypt_u32_property(raw_key, NCRYPT_LENGTH_PROPERTY)?;

    // Cross-check against certificate SPKI algorithm OID.
    // SAFETY: `cert` is a live non-null `CERT_CONTEXT`.
    let cert_ref = unsafe { &*cert };
    // SAFETY: `pCertInfo` was validated non-null in `validate_ca_certificate`.
    let cert_info = unsafe { &*cert_ref.pCertInfo };
    let spki_oid_ptr = cert_info.SubjectPublicKeyInfo.Algorithm.pszObjId;
    eyre::ensure!(!spki_oid_ptr.is_null(), "Root CA SPKI OID missing");
    // SAFETY: `pszObjId` is a NUL-terminated ASCII OID string owned by `CERT_INFO`.
    let spki_oid = unsafe { CStr::from_ptr(spki_oid_ptr.cast()) }.to_str()?;
    // SAFETY: `szOID_ECC_PUBLIC_KEY` is a static NUL-terminated ASCII OID string.
    let ecc_oid = unsafe { CStr::from_ptr(szOID_ECC_PUBLIC_KEY.cast()) }.to_str()?;
    // SAFETY: `szOID_RSA_RSA` is a static NUL-terminated ASCII OID string.
    let rsa_oid = unsafe { CStr::from_ptr(szOID_RSA_RSA.cast()) }.to_str()?;

    if spki_oid == ecc_oid {
        match (alg_name.as_str(), key_bits) {
            ("ECDSA_P384" | "ECDH_P384" | "ECDSA" | "ECDH", 384) => {
                Ok((CngCaKeyKind::EcdsaP384, &PKCS_ECDSA_P384_SHA384))
            }
            ("ECDSA_P256" | "ECDH_P256" | "ECDSA" | "ECDH", 256) => {
                Ok((CngCaKeyKind::EcdsaP256, &PKCS_ECDSA_P256_SHA256))
            }
            _ => Err(eyre::eyre!(
                "unsupported Root CA ECDSA curve (supported: P-256 and P-384)"
            )),
        }
    } else if spki_oid == rsa_oid && alg_name == "RSA" {
        eyre::ensure!(
            key_bits >= 2048,
            "Root CA RSA key must be at least 2048 bits"
        );
        Ok((CngCaKeyKind::RsaSha256, &PKCS_RSA_SHA256))
    } else {
        Err(eyre::eyre!(
            "unsupported Root CA signing algorithm (supported: ECDSA P-384, ECDSA P-256, RSA)"
        ))
    }
}

fn query_ncrypt_string_property(key: NCRYPT_KEY_HANDLE, property: PCWSTR) -> eyre::Result<String> {
    let mut len = 0_u32;
    // SAFETY: Queries byte length of string property on live CNG key handle.
    let size_status =
        unsafe { NCryptGetProperty(key, property, ptr::null_mut(), 0, &raw mut len, 0) };
    eyre::ensure!(
        size_status == 0 && (2..=256).contains(&len),
        "failed to query CNG key string property"
    );
    let mut buf = vec![0_u8; len as usize];
    let mut written = 0_u32;
    // SAFETY: `buf` has exact byte length `len` for synchronous CNG property copy.
    let read_status =
        unsafe { NCryptGetProperty(key, property, buf.as_mut_ptr(), len, &raw mut written, 0) };
    eyre::ensure!(read_status == 0, "failed to read CNG key string property");
    let slice = &buf[..(written as usize).min(buf.len())];
    let (pairs, _rem) = slice.as_chunks::<2>();
    let wide: Vec<u16> = pairs.iter().map(|pair| u16::from_ne_bytes(*pair)).collect();
    Ok(String::from_utf16_lossy(&wide)
        .trim_end_matches('\0')
        .to_owned())
}

fn query_ncrypt_u32_property(key: NCRYPT_KEY_HANDLE, property: PCWSTR) -> eyre::Result<u32> {
    let mut bytes = [0_u8; 4];
    let mut written = 0_u32;
    // SAFETY: `bytes` is a 4-byte writable buffer for a DWORD CNG property.
    let status =
        unsafe { NCryptGetProperty(key, property, bytes.as_mut_ptr(), 4, &raw mut written, 0) };
    eyre::ensure!(
        status == 0 && written == 4,
        "failed to read CNG key numeric property"
    );
    Ok(u32::from_ne_bytes(bytes))
}

fn encode_ecdsa_der_signature(raw_rs: &[u8], coord_len: usize) -> eyre::Result<Vec<u8>> {
    eyre::ensure!(
        raw_rs.len() == coord_len * 2,
        "unexpected CNG ECDSA signature length"
    );
    let r = encode_der_integer(&raw_rs[..coord_len])?;
    let s = encode_der_integer(&raw_rs[coord_len..])?;
    let body_len = r.len() + s.len();
    let mut seq = Vec::with_capacity(4 + body_len);
    seq.push(0x30);
    push_der_length(&mut seq, body_len)?;
    seq.extend_from_slice(&r);
    seq.extend_from_slice(&s);
    Ok(seq)
}

fn encode_der_integer(bytes: &[u8]) -> eyre::Result<Vec<u8>> {
    let trimmed = bytes
        .iter()
        .position(|&byte| byte != 0)
        .map_or(&bytes[bytes.len() - 1..], |idx| &bytes[idx..]);
    let needs_zero = trimmed[0] & 0x80 != 0;
    let value_len = trimmed.len() + usize::from(needs_zero);
    let mut out = Vec::with_capacity(4 + value_len);
    out.push(0x02);
    push_der_length(&mut out, value_len)?;
    if needs_zero {
        out.push(0x00);
    }
    out.extend_from_slice(trimmed);
    Ok(out)
}

fn push_der_length(out: &mut Vec<u8>, len: usize) -> eyre::Result<()> {
    if len < 0x80 {
        out.push(u8::try_from(len)?);
    } else if len <= 0xFF {
        out.push(0x81);
        out.push(u8::try_from(len)?);
    } else {
        let high = u8::try_from(len >> 8)?;
        let low = u8::try_from(len & 0xFF)?;
        out.push(0x82);
        out.push(high);
        out.push(low);
    }
    Ok(())
}
