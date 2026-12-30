use windows_sys::Win32::Security::Cryptography::NCRYPT_KEY_HANDLE;
use windows_sys::Win32::Security::Cryptography::NCryptFreeObject;

/// RAII wrapper around a Windows CNG `NCRYPT_KEY_HANDLE` freed via `NCryptFreeObject`.
#[derive(Debug)]
pub(super) struct OwnedNCryptKey(pub(super) NCRYPT_KEY_HANDLE);

impl Drop for OwnedNCryptKey {
    fn drop(&mut self) {
        if self.0 != 0 {
            // SAFETY: `self.0` was acquired as an owned CNG key handle and is freed once here.
            let _ = unsafe { NCryptFreeObject(self.0) };
            self.0 = 0;
        }
    }
}
