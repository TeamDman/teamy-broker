use std::ptr;
use windows_sys::Win32::Security::Cryptography::BCRYPT_KEY_HANDLE;
use windows_sys::Win32::Security::Cryptography::BCryptDestroyKey;

/// RAII wrapper around a Windows CNG `BCRYPT_KEY_HANDLE`.
#[derive(Debug)]
pub(super) struct OwnedBcryptKey(pub(super) BCRYPT_KEY_HANDLE);

impl Drop for OwnedBcryptKey {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: `self.0` was created by CNG (`CryptImportPublicKeyInfoEx2` or `BCryptGenerateKeyPair`) and is destroyed once here.
            let _ = unsafe { BCryptDestroyKey(self.0) };
            self.0 = ptr::null_mut();
        }
    }
}
