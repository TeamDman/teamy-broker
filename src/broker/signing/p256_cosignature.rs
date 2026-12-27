use super::base64_decode::decode_base64_no_wrap;
use super::owned_bcrypt_key::OwnedBcryptKey;
use sha2::Digest;
use sha2::Sha256;
use std::mem;
use std::ptr;
use windows_sys::Win32::Security::Cryptography::BCRYPT_ALGORITHM_NAME;
use windows_sys::Win32::Security::Cryptography::BCRYPT_KEY_HANDLE;
use windows_sys::Win32::Security::Cryptography::BCRYPT_KEY_LENGTH;
use windows_sys::Win32::Security::Cryptography::BCryptGetProperty;
use windows_sys::Win32::Security::Cryptography::BCryptVerifySignature;
use windows_sys::Win32::Security::Cryptography::CERT_PUBLIC_KEY_INFO;
use windows_sys::Win32::Security::Cryptography::CRYPT_OID_INFO_PUBKEY_SIGN_KEY_FLAG;
use windows_sys::Win32::Security::Cryptography::CryptDecodeObjectEx;
use windows_sys::Win32::Security::Cryptography::CryptImportPublicKeyInfoEx2;
use windows_sys::Win32::Security::Cryptography::X509_ASN_ENCODING;
use windows_sys::Win32::Security::Cryptography::X509_PUBLIC_KEY_INFO;

const MAX_SPKI_DER_BYTES: usize = 512;
const MAX_SIGNATURE_BYTES: usize = 256;
const P256_COORDINATE_LEN: usize = 32;
const P256_RAW_SIGNATURE_LEN: usize = 64;

/// Validate that `spki_b64` is canonical `NO_WRAP` Base64 for an X.509 DER `SubjectPublicKeyInfo`
/// ECDSA P-256 public key importable by Windows CNG, returning the lowercase 64-char hex SHA-256
/// digest of the decoded DER SPKI bytes.
///
/// # Errors
/// Fails on invalid Base64, invalid X.509 SPKI DER, CNG import errors, or non-ECDSA-P256 keys.
pub fn validate_and_fingerprint_p256_spki(spki_b64: &str) -> eyre::Result<String> {
    let (der, _key) = import_p256_spki(spki_b64)?;
    Ok(format!("{:x}", Sha256::digest(&der)))
}

/// Verify a Base64 (`NO_WRAP`) ECDSA P-256 co-signature over `SHA-256(payload)` against `spki_b64`.
///
/// Accepts both ASN.1 DER `SEQUENCE { INTEGER r, INTEGER s }` (emitted by Android Keystore
/// `SHA256withECDSA`) and 64-byte IEEE P1363 `r || s`.
///
/// # Errors
/// Fails if `spki_b64` or `signature_b64` cannot be decoded/validated or if CNG rejects the signature.
pub fn verify_p256_cosignature(
    spki_b64: &str,
    payload: &[u8],
    signature_b64: &str,
) -> eyre::Result<()> {
    let (_der, key) = import_p256_spki(spki_b64)?;
    let sig_bytes = decode_base64_no_wrap(signature_b64, MAX_SIGNATURE_BYTES)?;
    let raw_signature = normalize_ecdsa_p256_signature(&sig_bytes)?;
    let digest = Sha256::digest(payload);

    // SAFETY: `key.0` is a validated 256-bit ECDSA P-256 CNG key handle, `digest` is 32 bytes,
    // and `raw_signature` is 64 bytes (`r || s`).
    let status = unsafe {
        BCryptVerifySignature(
            key.0,
            ptr::null(),
            digest.as_ptr(),
            u32::try_from(digest.len())?,
            raw_signature.as_ptr(),
            u32::try_from(raw_signature.len())?,
            0,
        )
    };
    eyre::ensure!(status == 0, "ECDSA P-256 co-signature verification failed");
    Ok(())
}

fn import_p256_spki(spki_b64: &str) -> eyre::Result<(Vec<u8>, OwnedBcryptKey)> {
    let der = decode_base64_no_wrap(spki_b64, MAX_SPKI_DER_BYTES)?;
    let der_len = u32::try_from(der.len())?;

    let mut decoded_len = 0_u32;
    // SAFETY: Querying decoded buffer size for `X509_PUBLIC_KEY_INFO` with null output pointer.
    let sized = unsafe {
        CryptDecodeObjectEx(
            X509_ASN_ENCODING,
            X509_PUBLIC_KEY_INFO,
            der.as_ptr(),
            der_len,
            0,
            ptr::null(),
            ptr::null_mut(),
            &raw mut decoded_len,
        )
    };
    eyre::ensure!(
        sized != 0 && usize::try_from(decoded_len)? >= mem::size_of::<CERT_PUBLIC_KEY_INFO>(),
        "invalid X.509 SubjectPublicKeyInfo DER"
    );

    let word_len = (decoded_len as usize).div_ceil(mem::size_of::<u64>());
    let mut aligned = vec![0_u64; word_len];
    let mut actual_len = decoded_len;
    // SAFETY: `aligned` is 8-byte aligned and at least `decoded_len` bytes long.
    let decoded = unsafe {
        CryptDecodeObjectEx(
            X509_ASN_ENCODING,
            X509_PUBLIC_KEY_INFO,
            der.as_ptr(),
            der_len,
            0,
            ptr::null(),
            aligned.as_mut_ptr().cast(),
            &raw mut actual_len,
        )
    };
    eyre::ensure!(decoded != 0, "failed decoding X.509 SubjectPublicKeyInfo");

    let mut raw_key: BCRYPT_KEY_HANDLE = ptr::null_mut();
    // SAFETY: `aligned` holds a valid decoded `CERT_PUBLIC_KEY_INFO` for the duration of the call,
    // and `raw_key` is immediately wrapped in `OwnedBcryptKey` on success.
    let imported = unsafe {
        CryptImportPublicKeyInfoEx2(
            X509_ASN_ENCODING,
            aligned.as_ptr().cast::<CERT_PUBLIC_KEY_INFO>(),
            CRYPT_OID_INFO_PUBKEY_SIGN_KEY_FLAG,
            ptr::null(),
            &raw mut raw_key,
        )
    };
    eyre::ensure!(
        imported != 0 && !raw_key.is_null(),
        "failed importing public key into Windows CNG"
    );
    let key = OwnedBcryptKey(raw_key);
    verify_is_ecdsa_p256_key(key.0)?;
    Ok((der, key))
}

fn verify_is_ecdsa_p256_key(key: BCRYPT_KEY_HANDLE) -> eyre::Result<()> {
    let mut alg_bytes_len = 0_u32;
    // SAFETY: Size query for `BCRYPT_ALGORITHM_NAME` on a live CNG key handle.
    let size_status = unsafe {
        BCryptGetProperty(
            key,
            BCRYPT_ALGORITHM_NAME,
            ptr::null_mut(),
            0,
            &raw mut alg_bytes_len,
            0,
        )
    };
    eyre::ensure!(
        size_status == 0 && (2..=128).contains(&alg_bytes_len),
        "failed querying CNG key algorithm"
    );

    let mut alg_buf = vec![0_u8; alg_bytes_len as usize];
    let mut actual_alg_len = 0_u32;
    // SAFETY: `alg_buf` has the exact length reported by CNG.
    let read_status = unsafe {
        BCryptGetProperty(
            key,
            BCRYPT_ALGORITHM_NAME,
            alg_buf.as_mut_ptr(),
            alg_bytes_len,
            &raw mut actual_alg_len,
            0,
        )
    };
    eyre::ensure!(read_status == 0, "failed reading CNG key algorithm");

    let slice = &alg_buf[..(actual_alg_len as usize).min(alg_buf.len())];
    let (pairs, _remainder) = slice.as_chunks::<2>();
    let wide_alg: Vec<u16> = pairs.iter().map(|pair| u16::from_ne_bytes(*pair)).collect();
    let alg_name = String::from_utf16_lossy(&wide_alg);
    eyre::ensure!(
        alg_name.trim_end_matches('\0') == "ECDSA_P256",
        "co-signer key must be ECDSA_P256"
    );

    let mut key_len_bytes = [0_u8; 4];
    let mut key_len_out = 0_u32;
    // SAFETY: `key_len_bytes` is a 4-byte writable DWORD buffer for `BCRYPT_KEY_LENGTH`.
    let len_status = unsafe {
        BCryptGetProperty(
            key,
            BCRYPT_KEY_LENGTH,
            key_len_bytes.as_mut_ptr(),
            4,
            &raw mut key_len_out,
            0,
        )
    };
    eyre::ensure!(
        len_status == 0 && key_len_out == 4,
        "failed reading CNG key length"
    );
    eyre::ensure!(
        u32::from_ne_bytes(key_len_bytes) == 256,
        "co-signer key length must be 256 bits"
    );
    Ok(())
}

/// Convert either raw 64-byte IEEE P1363 `r || s` or ASN.1 DER `SEQUENCE { INTEGER r, INTEGER s }`
/// into the 64-byte `r || s` representation expected by CNG `BCryptVerifySignature`.
fn normalize_ecdsa_p256_signature(bytes: &[u8]) -> eyre::Result<[u8; P256_RAW_SIGNATURE_LEN]> {
    if bytes.len() == P256_RAW_SIGNATURE_LEN {
        let mut raw = [0_u8; P256_RAW_SIGNATURE_LEN];
        raw.copy_from_slice(bytes);
        return Ok(raw);
    }

    eyre::ensure!(
        bytes.len() >= 8 && bytes[0] == 0x30,
        "ECDSA P-256 signature must be 64-byte raw or ASN.1 DER SEQUENCE"
    );
    let (seq_len, mut offset) = parse_der_length(bytes, 1)?;
    eyre::ensure!(
        offset + seq_len == bytes.len(),
        "ECDSA DER signature has unexpected trailing bytes"
    );

    let (r, next_offset) = parse_der_integer_32(bytes, offset)?;
    offset = next_offset;
    let (s, end_offset) = parse_der_integer_32(bytes, offset)?;
    eyre::ensure!(
        end_offset == bytes.len(),
        "ECDSA DER signature contains extra elements"
    );

    let mut raw = [0_u8; P256_RAW_SIGNATURE_LEN];
    raw[..P256_COORDINATE_LEN].copy_from_slice(&r);
    raw[P256_COORDINATE_LEN..].copy_from_slice(&s);
    Ok(raw)
}

fn parse_der_length(bytes: &[u8], offset: usize) -> eyre::Result<(usize, usize)> {
    let first = *bytes
        .get(offset)
        .ok_or_else(|| eyre::eyre!("truncated DER length"))?;
    if first & 0x80 == 0 {
        return Ok((usize::from(first), offset + 1));
    }
    let count = usize::from(first & 0x7F);
    eyre::ensure!(count == 1, "unsupported DER length encoding");
    let len = *bytes
        .get(offset + 1)
        .ok_or_else(|| eyre::eyre!("truncated long-form DER length"))?;
    eyre::ensure!(len >= 0x80, "non-canonical long-form DER length");
    Ok((usize::from(len), offset + 2))
}

fn parse_der_integer_32(
    bytes: &[u8],
    offset: usize,
) -> eyre::Result<([u8; P256_COORDINATE_LEN], usize)> {
    eyre::ensure!(
        bytes.get(offset) == Some(&0x02),
        "expected ASN.1 INTEGER tag in ECDSA DER signature"
    );
    let (len, value_start) = parse_der_length(bytes, offset + 1)?;
    let value_end = value_start + len;
    let slice = bytes
        .get(value_start..value_end)
        .ok_or_else(|| eyre::eyre!("truncated INTEGER in ECDSA DER signature"))?;
    eyre::ensure!(!slice.is_empty(), "empty INTEGER in ECDSA DER signature");
    eyre::ensure!(
        slice[0] & 0x80 == 0,
        "negative INTEGER in ECDSA DER signature"
    );
    let trimmed = if slice.len() > 1 && slice[0] == 0x00 {
        eyre::ensure!(
            slice[1] & 0x80 != 0,
            "non-minimal leading zero in ECDSA DER INTEGER"
        );
        &slice[1..]
    } else {
        slice
    };
    eyre::ensure!(
        trimmed.len() <= P256_COORDINATE_LEN,
        "ECDSA P-256 INTEGER exceeds 32 bytes"
    );
    let mut padded = [0_u8; P256_COORDINATE_LEN];
    padded[P256_COORDINATE_LEN - trimmed.len()..].copy_from_slice(trimmed);
    Ok((padded, value_end))
}

#[cfg(test)]
pub(crate) mod test_support {
    use super::OwnedBcryptKey;
    use crate::broker::signing::base64_decode::encode_base64_no_wrap;
    use sha2::Digest;
    use sha2::Sha256;
    use std::mem;
    use std::ptr;
    use windows_sys::Win32::Security::Cryptography::BCRYPT_ALG_HANDLE;
    use windows_sys::Win32::Security::Cryptography::BCRYPT_ECCKEY_BLOB;
    use windows_sys::Win32::Security::Cryptography::BCRYPT_ECCPUBLIC_BLOB;
    use windows_sys::Win32::Security::Cryptography::BCRYPT_ECDSA_P256_ALGORITHM;
    use windows_sys::Win32::Security::Cryptography::BCRYPT_KEY_HANDLE;
    use windows_sys::Win32::Security::Cryptography::BCryptCloseAlgorithmProvider;
    use windows_sys::Win32::Security::Cryptography::BCryptExportKey;
    use windows_sys::Win32::Security::Cryptography::BCryptFinalizeKeyPair;
    use windows_sys::Win32::Security::Cryptography::BCryptGenerateKeyPair;
    use windows_sys::Win32::Security::Cryptography::BCryptOpenAlgorithmProvider;
    use windows_sys::Win32::Security::Cryptography::BCryptSignHash;

    // Standard X.509 SubjectPublicKeyInfo header for uncompressed ECDSA P-256 (27 bytes + 64 bytes X||Y = 91 bytes).
    const P256_SPKI_PREFIX: [u8; 27] = [
        0x30, 0x59, 0x30, 0x13, 0x06, 0x07, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01, 0x06, 0x08,
        0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07, 0x03, 0x42, 0x00, 0x04,
    ];

    struct OwnedBcryptAlg(BCRYPT_ALG_HANDLE);

    impl Drop for OwnedBcryptAlg {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: `self.0` was opened by `BCryptOpenAlgorithmProvider`.
                let _ = unsafe { BCryptCloseAlgorithmProvider(self.0, 0) };
                self.0 = ptr::null_mut();
            }
        }
    }

    pub(crate) struct EphemeralP256Cosigner {
        key: OwnedBcryptKey,
        pub(crate) spki_b64: String,
        pub(crate) spki_sha256: String,
    }

    impl EphemeralP256Cosigner {
        pub(crate) fn generate() -> eyre::Result<Self> {
            let mut raw_alg: BCRYPT_ALG_HANDLE = ptr::null_mut();
            // SAFETY: Opening CNG ECDSA_P256 algorithm provider.
            let open_status = unsafe {
                BCryptOpenAlgorithmProvider(
                    &raw mut raw_alg,
                    BCRYPT_ECDSA_P256_ALGORITHM,
                    ptr::null(),
                    0,
                )
            };
            eyre::ensure!(open_status == 0 && !raw_alg.is_null(), "open alg failed");
            let alg = OwnedBcryptAlg(raw_alg);

            let mut raw_key: BCRYPT_KEY_HANDLE = ptr::null_mut();
            // SAFETY: Generating an ephemeral 256-bit ECDSA key pair.
            let gen_status = unsafe { BCryptGenerateKeyPair(alg.0, &raw mut raw_key, 256, 0) };
            eyre::ensure!(gen_status == 0 && !raw_key.is_null(), "generate key failed");
            let key = OwnedBcryptKey(raw_key);

            // SAFETY: Finalizing the newly generated key pair before use.
            let fin_status = unsafe { BCryptFinalizeKeyPair(key.0, 0) };
            eyre::ensure!(fin_status == 0, "finalize key failed");

            let mut blob_len = 0_u32;
            // SAFETY: Querying public key blob byte length.
            let size_status = unsafe {
                BCryptExportKey(
                    key.0,
                    ptr::null_mut(),
                    BCRYPT_ECCPUBLIC_BLOB,
                    ptr::null_mut(),
                    0,
                    &raw mut blob_len,
                    0,
                )
            };
            eyre::ensure!(size_status == 0, "export size failed");

            let mut blob = vec![0_u8; blob_len as usize];
            // SAFETY: Exporting ECDSA P-256 public coordinates into `blob`.
            let exp_status = unsafe {
                BCryptExportKey(
                    key.0,
                    ptr::null_mut(),
                    BCRYPT_ECCPUBLIC_BLOB,
                    blob.as_mut_ptr(),
                    blob_len,
                    &raw mut blob_len,
                    0,
                )
            };
            eyre::ensure!(exp_status == 0, "export key failed");

            let header_len = mem::size_of::<BCRYPT_ECCKEY_BLOB>();
            eyre::ensure!(blob.len() == header_len + 64, "unexpected ECC blob size");
            let mut spki_der = Vec::with_capacity(P256_SPKI_PREFIX.len() + 64);
            spki_der.extend_from_slice(&P256_SPKI_PREFIX);
            spki_der.extend_from_slice(&blob[header_len..]);
            let spki_sha256 = format!("{:x}", Sha256::digest(&spki_der));
            let spki_b64 = encode_base64_no_wrap(&spki_der);
            Ok(Self {
                key,
                spki_b64,
                spki_sha256,
            })
        }

        pub(crate) fn sign_raw_bytes(&self, payload: &[u8]) -> eyre::Result<Vec<u8>> {
            let digest = Sha256::digest(payload);
            let mut sig_len = 0_u32;
            // SAFETY: Querying ECDSA P-256 signature buffer size.
            let size_status = unsafe {
                BCryptSignHash(
                    self.key.0,
                    ptr::null(),
                    digest.as_ptr(),
                    u32::try_from(digest.len())?,
                    ptr::null_mut(),
                    0,
                    &raw mut sig_len,
                    0,
                )
            };
            eyre::ensure!(size_status == 0, "sign size query failed");

            let mut sig = vec![0_u8; sig_len as usize];
            // SAFETY: Writing ECDSA P-256 signature into `sig`.
            let sign_status = unsafe {
                BCryptSignHash(
                    self.key.0,
                    ptr::null(),
                    digest.as_ptr(),
                    u32::try_from(digest.len())?,
                    sig.as_mut_ptr(),
                    sig_len,
                    &raw mut sig_len,
                    0,
                )
            };
            eyre::ensure!(sign_status == 0, "sign failed");
            sig.truncate(sig_len as usize);
            Ok(sig)
        }

        pub(crate) fn sign_raw_b64(&self, payload: &[u8]) -> eyre::Result<String> {
            Ok(encode_base64_no_wrap(&self.sign_raw_bytes(payload)?))
        }

        pub(crate) fn sign_der_b64(&self, payload: &[u8]) -> eyre::Result<String> {
            let raw = self.sign_raw_bytes(payload)?;
            Ok(encode_base64_no_wrap(&encode_der_signature(&raw)))
        }
    }

    fn encode_der_signature(raw_64: &[u8]) -> Vec<u8> {
        fn der_int(bytes: &[u8]) -> Vec<u8> {
            let trimmed = bytes
                .iter()
                .position(|&byte| byte != 0)
                .map_or(&bytes[bytes.len() - 1..], |idx| &bytes[idx..]);
            let needs_zero = trimmed[0] & 0x80 != 0;
            let mut out = Vec::with_capacity(2 + usize::from(needs_zero) + trimmed.len());
            out.push(0x02);
            out.push(u8::try_from(trimmed.len() + usize::from(needs_zero)).unwrap());
            if needs_zero {
                out.push(0x00);
            }
            out.extend_from_slice(trimmed);
            out
        }
        let r = der_int(&raw_64[..32]);
        let s = der_int(&raw_64[32..]);
        let mut seq = Vec::with_capacity(2 + r.len() + s.len());
        seq.push(0x30);
        seq.push(u8::try_from(r.len() + s.len()).unwrap());
        seq.extend_from_slice(&r);
        seq.extend_from_slice(&s);
        seq
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::EphemeralP256Cosigner;
    use super::validate_and_fingerprint_p256_spki;
    use super::verify_p256_cosignature;
    use crate::broker::signing::base64_decode::encode_base64_no_wrap;

    #[test]
    fn verifies_der_and_raw_p256_signatures_and_rejects_tampering_wrong_key_and_bad_spki()
    -> eyre::Result<()> {
        let cosigner = EphemeralP256Cosigner::generate()?;
        let fingerprint = validate_and_fingerprint_p256_spki(&cosigner.spki_b64)?;
        assert_eq!(fingerprint, cosigner.spki_sha256);
        assert_eq!(fingerprint.len(), 64);

        let payload = b"teamy-mft-signed-update-manifest-v1\nschema_version=1\nupdate_sequence=9\n";
        let der_sig_b64 = cosigner.sign_der_b64(payload)?;
        let raw_sig_b64 = cosigner.sign_raw_b64(payload)?;

        verify_p256_cosignature(&cosigner.spki_b64, payload, &der_sig_b64)?;
        verify_p256_cosignature(&cosigner.spki_b64, payload, &raw_sig_b64)?;

        // Tampered payload rejected.
        let _ = verify_p256_cosignature(&cosigner.spki_b64, b"tampered", &der_sig_b64)
            .expect_err("tampered payload must fail");
        let _ = verify_p256_cosignature(&cosigner.spki_b64, b"tampered", &raw_sig_b64)
            .expect_err("tampered payload must fail");

        // Wrong key rejected.
        let other = EphemeralP256Cosigner::generate()?;
        let _ = verify_p256_cosignature(&other.spki_b64, payload, &der_sig_b64)
            .expect_err("wrong key must fail");

        // Whitespace in base64 SPKI or signature rejected (strict NO_WRAP).
        let _ = validate_and_fingerprint_p256_spki(&format!("{}\n", cosigner.spki_b64))
            .expect_err("whitespace in SPKI must fail");
        let _ = verify_p256_cosignature(&cosigner.spki_b64, payload, &format!(" {der_sig_b64}"))
            .expect_err("whitespace in signature must fail");

        // Invalid SPKI rejected.
        let _ = validate_and_fingerprint_p256_spki("not-base64!")
            .expect_err("invalid base64 SPKI must fail");
        let _ = validate_and_fingerprint_p256_spki(&encode_base64_no_wrap(b"not-asn1-spki"))
            .expect_err("non-SPKI DER must fail");
        Ok(())
    }
}
