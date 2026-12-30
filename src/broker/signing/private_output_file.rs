use super::artifact_integrity::verify_no_reparse_points;
use super::owned_security_descriptor::OwnedSecurityDescriptor;
use super::temp_output_guard::TempOutputGuard;
use crate::platform::atomic_file::replace_file;
use std::fs;
use std::fs::File;
use std::fs::OpenOptions;
use std::io::Write;
use std::mem;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::FromRawHandle;
use std::path::Component;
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
use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_NORMAL;
use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
use windows_sys::Win32::Storage::FileSystem::GetFileAttributesW;
use windows_sys::Win32::Storage::FileSystem::INVALID_FILE_ATTRIBUTES;

/// Staged private file guard that shreds and removes its temporary file on drop unless disarmed.
#[derive(Debug)]
struct StagedPrivateFile {
    path: Option<PathBuf>,
    byte_len: usize,
}

impl StagedPrivateFile {
    const fn new(path: PathBuf, byte_len: usize) -> Self {
        Self {
            path: Some(path),
            byte_len,
        }
    }

    fn disarm(&mut self) {
        self.path = None;
    }
}

impl Drop for StagedPrivateFile {
    fn drop(&mut self) {
        if let Some(path) = self.path.take() {
            if let Ok(mut file) = OpenOptions::new().write(true).open(&path) {
                let zeros = vec![0_u8; self.byte_len.max(64)];
                let _ = file.write_all(&zeros);
                let _ = file.sync_all();
            }
            let _ = fs::remove_file(path);
        }
    }
}

/// Atomically write the TLS certificate chain PEM to `cert_out` and the private key PEM to
/// `key_out`, enforcing a strict current-user-only protected Windows DACL on `key_out` (and on
/// any newly created parent directories for `key_out`).
///
/// # Errors
/// Fails on relative paths, reparse points, directory targets, or atomic staging/replacement errors.
pub(super) fn write_tls_cert_and_private_key(
    cert_out: &Path,
    chain_pem: &[u8],
    key_out: &Path,
    key_pem: &[u8],
) -> eyre::Result<()> {
    eyre::ensure!(
        cert_out.is_absolute() && key_out.is_absolute(),
        "TLS output paths must be absolute"
    );
    eyre::ensure!(
        !chain_pem.is_empty() && !key_pem.is_empty(),
        "TLS output payloads must not be empty"
    );

    let key_parent = key_out
        .parent()
        .ok_or_else(|| eyre::eyre!("private key output path requires a parent directory"))?;
    let cert_parent = cert_out
        .parent()
        .ok_or_else(|| eyre::eyre!("certificate output path requires a parent directory"))?;

    ensure_directory_tree(key_parent, true)?;
    ensure_directory_tree(cert_parent, false)?;
    ensure_not_reparse_or_dir(key_out)?;
    ensure_not_reparse_or_dir(cert_out)?;

    let temp_key = key_parent.join(format!(".teamy-tls-key-{}.tmp", Uuid::new_v4()));
    let mut key_guard = create_and_write_private_file(&temp_key, key_pem)?;

    let temp_cert = cert_parent.join(format!(".teamy-tls-cert-{}.tmp", Uuid::new_v4()));
    let mut cert_guard = TempOutputGuard::new(temp_cert.clone());
    write_staged_cert_file(&temp_cert, chain_pem)?;

    replace_file(&temp_key, key_out)?;
    key_guard.disarm();
    replace_file(&temp_cert, cert_out)?;
    cert_guard.disarm();
    Ok(())
}

fn write_staged_cert_file(path: &Path, chain_pem: &[u8]) -> eyre::Result<()> {
    let mut cert_file = OpenOptions::new().write(true).create_new(true).open(path)?;
    cert_file.write_all(chain_pem)?;
    cert_file.sync_all()?;
    Ok(())
}

fn ensure_directory_tree(dir: &Path, user_private_new_dirs: bool) -> eyre::Result<()> {
    eyre::ensure!(dir.is_absolute(), "output directory must be absolute");
    let descriptor = if user_private_new_dirs {
        Some(OwnedSecurityDescriptor::current_user_private()?)
    } else {
        None
    };

    let mut current = PathBuf::new();
    for component in dir.components() {
        current.push(component.as_os_str());
        if matches!(component, Component::Prefix(_) | Component::RootDir) {
            continue;
        }
        let wide: Vec<u16> = current.as_os_str().encode_wide().chain(Some(0)).collect();
        // SAFETY: `wide` is a live NUL-terminated UTF-16 path.
        let attrs = unsafe { GetFileAttributesW(wide.as_ptr()) };
        if attrs == INVALID_FILE_ATTRIBUTES {
            if let Some(sd) = &descriptor {
                let attributes = SECURITY_ATTRIBUTES {
                    nLength: u32::try_from(mem::size_of::<SECURITY_ATTRIBUTES>())?,
                    lpSecurityDescriptor: sd.as_ptr(),
                    bInheritHandle: 0,
                };
                // SAFETY: `wide` and `attributes` remain live across synchronous `CreateDirectoryW`.
                let created = unsafe { CreateDirectoryW(wide.as_ptr(), &raw const attributes) };
                if created == 0 {
                    // SAFETY: reads error code immediately following `CreateDirectoryW`.
                    let err = unsafe { GetLastError() };
                    eyre::ensure!(
                        err == ERROR_ALREADY_EXISTS,
                        "failed to create user-private TLS output directory"
                    );
                }
            } else {
                fs::create_dir(&current)?;
            }
        } else {
            eyre::ensure!(
                attrs & FILE_ATTRIBUTE_REPARSE_POINT == 0,
                "reparse points are not permitted in TLS output path"
            );
        }
    }
    verify_no_reparse_points(dir)?;
    eyre::ensure!(
        fs::symlink_metadata(dir)?.file_type().is_dir(),
        "TLS output parent path must be a directory"
    );
    Ok(())
}

fn ensure_not_reparse_or_dir(path: &Path) -> eyre::Result<()> {
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    // SAFETY: `wide` is a live NUL-terminated UTF-16 path.
    let attrs = unsafe { GetFileAttributesW(wide.as_ptr()) };
    if attrs == INVALID_FILE_ATTRIBUTES {
        return Ok(());
    }
    eyre::ensure!(
        attrs & FILE_ATTRIBUTE_REPARSE_POINT == 0,
        "reparse points are not permitted at TLS output path"
    );
    eyre::ensure!(
        fs::symlink_metadata(path)?.file_type().is_file(),
        "TLS output path must not be a directory"
    );
    Ok(())
}

fn create_and_write_private_file(path: &Path, bytes: &[u8]) -> eyre::Result<StagedPrivateFile> {
    let descriptor = OwnedSecurityDescriptor::current_user_private()?;
    let attributes = SECURITY_ATTRIBUTES {
        nLength: u32::try_from(mem::size_of::<SECURITY_ATTRIBUTES>())?,
        lpSecurityDescriptor: descriptor.as_ptr(),
        bInheritHandle: 0,
    };
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    // SAFETY: `wide` and `attributes` remain live across synchronous `CreateFileW`.
    // `CREATE_NEW` atomically creates the file with our protected current-user-only DACL.
    let handle = unsafe {
        CreateFileW(
            wide.as_ptr(),
            GENERIC_WRITE,
            0,
            &raw const attributes,
            CREATE_NEW,
            FILE_ATTRIBUTE_NORMAL,
            ptr::null_mut(),
        )
    };
    eyre::ensure!(
        handle != INVALID_HANDLE_VALUE && !handle.is_null(),
        "failed to create user-private TLS key file"
    );
    // SAFETY: `handle` is a newly created valid file handle owned exclusively by `File`.
    let mut file = unsafe { File::from_raw_handle(handle.cast()) };
    let guard = StagedPrivateFile::new(path.to_path_buf(), bytes.len());
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    Ok(guard)
}
