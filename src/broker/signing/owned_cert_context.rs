use std::ptr;
use windows_sys::Win32::Security::Cryptography::CERT_CONTEXT;
use windows_sys::Win32::Security::Cryptography::CertFreeCertificateContext;

/// RAII wrapper around a Win32 Crypt32 `PCCERT_CONTEXT` pointer.
#[derive(Debug)]
pub(super) struct OwnedCertContext(pub(super) *const CERT_CONTEXT);

impl Drop for OwnedCertContext {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: `self.0` was returned by `CertFindCertificateInStore` and is freed once here.
            let _ = unsafe { CertFreeCertificateContext(self.0) };
            self.0 = ptr::null();
        }
    }
}
