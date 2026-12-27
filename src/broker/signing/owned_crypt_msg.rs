use std::ffi::c_void;
use std::ptr;
use windows_sys::Win32::Security::Cryptography::CryptMsgClose;

/// RAII wrapper around a Win32 Crypt32 `HCRYPTMSG` handle.
#[derive(Debug)]
pub(super) struct OwnedCryptMsg(pub(super) *mut c_void);

impl Drop for OwnedCryptMsg {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: `self.0` was returned by `CryptQueryObject` and is closed once here.
            let _ = unsafe { CryptMsgClose(self.0.cast_const()) };
            self.0 = ptr::null_mut();
        }
    }
}
