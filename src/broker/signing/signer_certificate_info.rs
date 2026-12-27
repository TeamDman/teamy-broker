use super::owned_cert_context::OwnedCertContext;
use super::owned_cert_store::OwnedCertStore;
use super::owned_crypt_msg::OwnedCryptMsg;
use sha2::Digest;
use sha2::Sha256;
use std::ffi::c_void;
use std::mem;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::ptr;
use std::slice;
use windows_sys::Win32::Security::Cryptography::CERT_CONTEXT;
use windows_sys::Win32::Security::Cryptography::CERT_FIND_SUBJECT_CERT;
use windows_sys::Win32::Security::Cryptography::CERT_INFO;
use windows_sys::Win32::Security::Cryptography::CERT_NAME_RDN_TYPE;
use windows_sys::Win32::Security::Cryptography::CERT_NAME_SIMPLE_DISPLAY_TYPE;
use windows_sys::Win32::Security::Cryptography::CERT_QUERY_CONTENT_FLAG_PKCS7_SIGNED;
use windows_sys::Win32::Security::Cryptography::CERT_QUERY_CONTENT_FLAG_PKCS7_SIGNED_EMBED;
use windows_sys::Win32::Security::Cryptography::CERT_QUERY_FORMAT_FLAG_BINARY;
use windows_sys::Win32::Security::Cryptography::CERT_QUERY_OBJECT_FILE;
use windows_sys::Win32::Security::Cryptography::CERT_X500_NAME_STR;
use windows_sys::Win32::Security::Cryptography::CMSG_SIGNER_INFO;
use windows_sys::Win32::Security::Cryptography::CMSG_SIGNER_INFO_PARAM;
use windows_sys::Win32::Security::Cryptography::CertFindCertificateInStore;
use windows_sys::Win32::Security::Cryptography::CertGetNameStringW;
use windows_sys::Win32::Security::Cryptography::CryptMsgGetParam;
use windows_sys::Win32::Security::Cryptography::CryptQueryObject;
use windows_sys::Win32::Security::Cryptography::PKCS_7_ASN_ENCODING;
use windows_sys::Win32::Security::Cryptography::X509_ASN_ENCODING;

/// Non-secret signer certificate metadata extracted via Win32 `CryptQueryObject`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignerCertificateInfo {
    pub thumbprint_sha256: String,
    pub subject: String,
}

impl SignerCertificateInfo {
    /// Extract the primary Authenticode signer certificate SHA-256 thumbprint and X.500 subject
    /// from a signed Windows file without spawning PowerShell.
    ///
    /// # Errors
    /// Fails if the file has no embedded or PKCS#7 Authenticode signature or certificate lookup fails.
    pub fn inspect_file(path: &Path) -> eyre::Result<Self> {
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        let mut encoding = 0_u32;
        let mut content_type = 0_u32;
        let mut format_type = 0_u32;
        let mut raw_store = ptr::null_mut();
        let mut raw_msg = ptr::null_mut();

        // SAFETY: `wide` is NUL-terminated UTF-16 and all out-pointers are valid writable locals.
        let queried = unsafe {
            CryptQueryObject(
                CERT_QUERY_OBJECT_FILE,
                wide.as_ptr().cast(),
                CERT_QUERY_CONTENT_FLAG_PKCS7_SIGNED | CERT_QUERY_CONTENT_FLAG_PKCS7_SIGNED_EMBED,
                CERT_QUERY_FORMAT_FLAG_BINARY,
                0,
                &raw mut encoding,
                &raw mut content_type,
                &raw mut format_type,
                &raw mut raw_store,
                &raw mut raw_msg,
                ptr::null_mut(),
            )
        };
        eyre::ensure!(
            queried != 0 && !raw_store.is_null() && !raw_msg.is_null(),
            "signed artifact certificate could not be queried"
        );
        let store = OwnedCertStore(raw_store);
        let msg = OwnedCryptMsg(raw_msg);

        let mut signer_info_size = 0_u32;
        // SAFETY: size query against our live `HCRYPTMSG` handle.
        let sized = unsafe {
            CryptMsgGetParam(
                msg.0.cast_const(),
                CMSG_SIGNER_INFO_PARAM,
                0,
                ptr::null_mut(),
                &raw mut signer_info_size,
            )
        };
        eyre::ensure!(
            sized != 0 && usize::try_from(signer_info_size)? >= mem::size_of::<CMSG_SIGNER_INFO>(),
            "signer information missing from signed artifact"
        );

        let word_count = (signer_info_size as usize).div_ceil(mem::size_of::<usize>());
        let mut buffer = vec![0_usize; word_count];
        // SAFETY: `buffer` is aligned and at least `signer_info_size` bytes for synchronous copy.
        let fetched = unsafe {
            CryptMsgGetParam(
                msg.0.cast_const(),
                CMSG_SIGNER_INFO_PARAM,
                0,
                buffer.as_mut_ptr().cast(),
                &raw mut signer_info_size,
            )
        };
        eyre::ensure!(
            fetched != 0,
            "failed to read signer information from signed artifact"
        );

        // SAFETY: `CryptMsgGetParam` populated a valid `CMSG_SIGNER_INFO` at the start of aligned `buffer`.
        let signer_info = unsafe { &*buffer.as_ptr().cast::<CMSG_SIGNER_INFO>() };
        // SAFETY: `CERT_INFO` is a plain Win32 C struct where all-zero is a valid base value before assigning fields.
        let mut cert_info: CERT_INFO = unsafe { mem::zeroed() };
        cert_info.Issuer = signer_info.Issuer;
        cert_info.SerialNumber = signer_info.SerialNumber;

        // SAFETY: `store.0` is live and `cert_info` references issuer/serial buffers inside live `buffer`.
        let raw_cert = unsafe {
            CertFindCertificateInStore(
                store.0,
                X509_ASN_ENCODING | PKCS_7_ASN_ENCODING,
                0,
                CERT_FIND_SUBJECT_CERT,
                (&raw const cert_info).cast(),
                ptr::null(),
            )
        };
        eyre::ensure!(
            !raw_cert.is_null(),
            "signer certificate not found in signature store"
        );
        let cert = OwnedCertContext(raw_cert.cast_const());

        // SAFETY: `cert.0` is a valid non-null `CERT_CONTEXT` owned by `OwnedCertContext`.
        let cert_ref = unsafe { &*cert.0 };
        eyre::ensure!(
            !cert_ref.pbCertEncoded.is_null() && cert_ref.cbCertEncoded > 0,
            "signer certificate encoding unavailable"
        );
        // SAFETY: `pbCertEncoded` points to `cbCertEncoded` valid DER bytes for the lifetime of `cert`.
        let der = unsafe {
            slice::from_raw_parts(cert_ref.pbCertEncoded, cert_ref.cbCertEncoded as usize)
        };
        let thumbprint_sha256 = format!("{:X}", Sha256::digest(der));
        let subject = extract_subject_name(cert.0)?;

        Ok(Self {
            thumbprint_sha256,
            subject,
        })
    }
}

fn extract_subject_name(cert: *const CERT_CONTEXT) -> eyre::Result<String> {
    let x500_flag = CERT_X500_NAME_STR;
    if let Some(rdn) =
        query_cert_name_string(cert, CERT_NAME_RDN_TYPE, (&raw const x500_flag).cast())
    {
        return Ok(rdn);
    }
    query_cert_name_string(cert, CERT_NAME_SIMPLE_DISPLAY_TYPE, ptr::null())
        .ok_or_else(|| eyre::eyre!("signer certificate subject unavailable"))
}

fn query_cert_name_string(
    cert: *const CERT_CONTEXT,
    name_type: u32,
    type_para: *const c_void,
) -> Option<String> {
    // SAFETY: length query against a live `CERT_CONTEXT`.
    let required = unsafe { CertGetNameStringW(cert, name_type, 0, type_para, ptr::null_mut(), 0) };
    if required <= 1 {
        return None;
    }
    let mut wide = vec![0_u16; required as usize];
    // SAFETY: `wide` has length `required` for synchronous UTF-16 write.
    let written =
        unsafe { CertGetNameStringW(cert, name_type, 0, type_para, wide.as_mut_ptr(), required) };
    if written <= 1 {
        return None;
    }
    let text = String::from_utf16(&wide[..(written as usize).saturating_sub(1)]).ok()?;
    let trimmed = text.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::env;
    use std::fs;
    use uuid::Uuid;

    #[test]
    fn unsigned_file_is_rejected_cleanly() {
        let path = env::temp_dir().join(format!("teamy-unsigned-{}.exe", Uuid::new_v4()));
        fs::write(&path, b"not a signed executable").unwrap();
        let _ = SignerCertificateInfo::inspect_file(&path).unwrap_err();
        let _ = fs::remove_file(&path);
    }
}
