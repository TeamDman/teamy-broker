use crate::platform::identity;
use std::ffi::c_void;
use std::ptr;
use windows_sys::Win32::Foundation::LocalFree;
use windows_sys::Win32::Security::Authorization::ConvertStringSecurityDescriptorToSecurityDescriptorW;

/// RAII wrapper around a Win32 security descriptor allocated by `ConvertStringSecurityDescriptorToSecurityDescriptorW`.
#[derive(Debug)]
pub(super) struct OwnedSecurityDescriptor {
    raw: *mut c_void,
}

impl OwnedSecurityDescriptor {
    /// Build a protected DACL granting full file access strictly to the current user SID.
    ///
    /// # Errors
    /// Fails if the current user SID cannot be resolved or Win32 SDDL conversion fails.
    pub(super) fn current_user_private() -> eyre::Result<Self> {
        let sddl = identity::wide(&format!("D:P(A;;FA;;;{})", identity::sid()?));
        let mut descriptor = ptr::null_mut();
        // SAFETY: `sddl` is a live NUL-terminated UTF-16 string and `descriptor` is writable.
        let ok = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                sddl.as_ptr(),
                1,
                &raw mut descriptor,
                ptr::null_mut(),
            )
        };
        eyre::ensure!(
            ok != 0 && !descriptor.is_null(),
            "private DACL security descriptor unavailable"
        );
        Ok(Self { raw: descriptor })
    }

    #[must_use]
    pub(super) const fn as_ptr(&self) -> *mut c_void {
        self.raw
    }
}

impl Drop for OwnedSecurityDescriptor {
    fn drop(&mut self) {
        if !self.raw.is_null() {
            // SAFETY: `self.raw` was allocated by `ConvertStringSecurityDescriptorToSecurityDescriptorW`.
            unsafe { LocalFree(self.raw) };
            self.raw = ptr::null_mut();
        }
    }
}
