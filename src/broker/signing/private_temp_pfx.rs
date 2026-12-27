use super::artifact_integrity::verify_no_reparse_points;
use super::owned_security_descriptor::OwnedSecurityDescriptor;
use std::fs;
use std::fs::File;
use std::fs::OpenOptions;
use std::io::Write;
use std::mem;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::FromRawHandle;
use std::path::Path;
use std::path::PathBuf;
use std::ptr;
use uuid::Uuid;
use windows_sys::Win32::Foundation::ERROR_ALREADY_EXISTS;
use windows_sys::Win32::Foundation::GENERIC_WRITE;
use windows_sys::Win32::Foundation::GetLastError;
use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
use windows_sys::Win32::Storage::FileSystem::CREATE_NEW;
use windows_sys::Win32::Storage::FileSystem::CreateDirectoryW;
use windows_sys::Win32::Storage::FileSystem::CreateFileW;
use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_TEMPORARY;

/// Ephemeral user-private DACL-protected `.pfx` staging file that shreds and deletes on drop.
#[derive(Debug)]
pub struct PrivateTempPfx {
    path: PathBuf,
    byte_len: usize,
}

impl PrivateTempPfx {
    /// Create a freshly generated DACL-protected `.pfx` file in `%LOCALAPPDATA%\teamy-broker\tmp-sign\`.
    ///
    /// # Errors
    /// Fails if the user data directory is unavailable, contains reparse points, or Win32 file creation fails.
    pub fn create_default(pfx_bytes: &[u8]) -> eyre::Result<Self> {
        Self::create_default_with_extension(pfx_bytes, "pfx")
    }

    /// Create a freshly generated DACL-protected `.p12` keystore in `%LOCALAPPDATA%\teamy-broker\tmp-sign\`.
    ///
    /// # Errors
    /// Fails if the user data directory is unavailable, contains reparse points, or Win32 file creation fails.
    pub fn create_default_p12(p12_bytes: &[u8]) -> eyre::Result<Self> {
        Self::create_default_with_extension(p12_bytes, "p12")
    }

    fn create_default_with_extension(bytes: &[u8], extension: &str) -> eyre::Result<Self> {
        let dir = directories_next::BaseDirs::new()
            .ok_or_else(|| eyre::eyre!("local data directory unavailable"))?
            .data_local_dir()
            .join("teamy-broker")
            .join("tmp-sign");
        Self::create_in_with_extension(&dir, bytes, extension)
    }

    /// Create a freshly generated DACL-protected `.pfx` file inside `dir`.
    ///
    /// # Errors
    /// Fails if `dir` is relative, contains reparse points, or Win32 private file creation/writing fails.
    pub fn create_in(dir: &Path, pfx_bytes: &[u8]) -> eyre::Result<Self> {
        Self::create_in_with_extension(dir, pfx_bytes, "pfx")
    }

    /// Create a freshly generated DACL-protected temporary keystore file with `extension` inside `dir`.
    ///
    /// # Errors
    /// Fails if `dir` is relative, `extension` is invalid, contains reparse points, or Win32 private file creation fails.
    pub fn create_in_with_extension(
        dir: &Path,
        pfx_bytes: &[u8],
        extension: &str,
    ) -> eyre::Result<Self> {
        eyre::ensure!(
            matches!(extension, "pfx" | "p12"),
            "unsupported temporary keystore extension"
        );
        eyre::ensure!(!pfx_bytes.is_empty(), "PFX payload must not be empty");
        eyre::ensure!(
            dir.is_absolute(),
            "signing staging directory must be absolute"
        );
        if let Some(parent) = dir.parent() {
            fs::create_dir_all(parent)?;
        }
        let descriptor = OwnedSecurityDescriptor::current_user_private()?;
        let attributes = SECURITY_ATTRIBUTES {
            nLength: u32::try_from(mem::size_of::<SECURITY_ATTRIBUTES>())?,
            lpSecurityDescriptor: descriptor.as_ptr(),
            bInheritHandle: 0,
        };
        let wide_dir: Vec<u16> = dir.as_os_str().encode_wide().chain(Some(0)).collect();
        // SAFETY: `wide_dir` and `attributes` stay live across synchronous `CreateDirectoryW`.
        let dir_created = unsafe { CreateDirectoryW(wide_dir.as_ptr(), &raw const attributes) };
        if dir_created == 0 {
            // SAFETY: reads error code immediately following `CreateDirectoryW`.
            let err = unsafe { GetLastError() };
            eyre::ensure!(
                err == ERROR_ALREADY_EXISTS,
                "failed to create private signing staging directory"
            );
        }
        verify_no_reparse_points(dir)?;

        let path = dir.join(format!("sign-{}.{extension}", Uuid::new_v4()));
        let wide_path: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        // SAFETY: `wide_path` and `attributes` stay live across synchronous `CreateFileW`;
        // `CREATE_NEW` fails if the filename exists and applies our user-private protected DACL atomically.
        let handle = unsafe {
            CreateFileW(
                wide_path.as_ptr(),
                GENERIC_WRITE,
                0,
                &raw const attributes,
                CREATE_NEW,
                FILE_ATTRIBUTE_TEMPORARY,
                ptr::null_mut(),
            )
        };
        eyre::ensure!(
            handle != INVALID_HANDLE_VALUE && !handle.is_null(),
            "failed to create private temporary PFX file"
        );
        // SAFETY: `handle` is a newly created valid file handle transferred exclusively to `File`.
        let mut file = unsafe { File::from_raw_handle(handle.cast()) };
        let guard = Self {
            path,
            byte_len: pfx_bytes.len(),
        };
        file.write_all(pfx_bytes)?;
        file.sync_all()?;
        drop(file);
        Ok(guard)
    }

    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for PrivateTempPfx {
    fn drop(&mut self) {
        if let Ok(mut file) = OpenOptions::new().write(true).open(&self.path) {
            let zeros = vec![0_u8; self.byte_len.max(64)];
            let _ = file.write_all(&zeros);
            let _ = file.sync_all();
        }
        let _ = fs::remove_file(&self.path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::identity;
    use std::env;
    use std::slice;
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Authorization::ConvertSecurityDescriptorToStringSecurityDescriptorW;
    use windows_sys::Win32::Security::Authorization::GetNamedSecurityInfoW;
    use windows_sys::Win32::Security::Authorization::SE_FILE_OBJECT;
    use windows_sys::Win32::Security::DACL_SECURITY_INFORMATION;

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

    #[test]
    fn creates_user_private_dacl_file_and_shreds_on_drop() {
        let root = env::temp_dir().join(format!("teamy-sign-pfx-test-{}", Uuid::new_v4()));
        let staging = root.join("tmp-sign");
        let payload = b"synthetic-ephemeral-pfx-bytes";

        let file_path = {
            let temp = PrivateTempPfx::create_in(&staging, payload).unwrap();
            let path = temp.path().to_path_buf();
            assert_eq!(fs::read(&path).unwrap(), payload);
            let sddl = read_dacl_sddl(&path);
            let sid = identity::sid().unwrap();
            assert!(sddl.starts_with("D:P("), "expected protected DACL: {sddl}");
            assert!(
                sddl.contains(&sid),
                "expected current user SID in DACL: {sddl}"
            );
            assert!(!sddl.contains("WD"), "DACL must not grant Everyone: {sddl}");
            path
        };

        assert!(
            !file_path.exists(),
            "PrivateTempPfx must delete file on drop"
        );
        fs::remove_dir_all(&root).unwrap();
    }
}
