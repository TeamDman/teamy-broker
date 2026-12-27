use std::ptr;
use windows_sys::Win32::Security::Cryptography::CertCloseStore;
use windows_sys::Win32::Security::Cryptography::HCERTSTORE;

/// RAII wrapper around a Win32 Crypt32 certificate store handle.
#[derive(Debug)]
pub(super) struct OwnedCertStore(pub(super) HCERTSTORE);

impl Drop for OwnedCertStore {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: `self.0` was returned by `CryptQueryObject` and is closed once here.
            let _ = unsafe { CertCloseStore(self.0, 0) };
            self.0 = ptr::null_mut();
        }
    }
}
