use sha2::Digest;
use sha2::Sha256;
use std::fs;
use std::fs::File;
use std::io::Read;
use std::os::windows::ffi::OsStrExt;
use std::path::Component;
use std::path::Path;
use std::path::PathBuf;
use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
use windows_sys::Win32::Storage::FileSystem::GetFileAttributesW;
use windows_sys::Win32::Storage::FileSystem::INVALID_FILE_ATTRIBUTES;

/// Verify that `path` is absolute and that neither `path` nor any ancestor directory is a reparse point.
///
/// # Errors
/// Rejects relative paths, missing components, or any component carrying `FILE_ATTRIBUTE_REPARSE_POINT`.
pub fn verify_no_reparse_points(path: &Path) -> eyre::Result<()> {
    eyre::ensure!(path.is_absolute(), "path must be absolute");
    let mut prefix = PathBuf::new();
    for component in path.components() {
        prefix.push(component.as_os_str());
        if matches!(component, Component::Prefix(_) | Component::RootDir) {
            continue;
        }
        let wide: Vec<u16> = prefix.as_os_str().encode_wide().chain(Some(0)).collect();
        // SAFETY: `wide` is a live NUL-terminated UTF-16 path.
        let attrs = unsafe { GetFileAttributesW(wide.as_ptr()) };
        eyre::ensure!(
            attrs != INVALID_FILE_ATTRIBUTES,
            "artifact path component is unavailable"
        );
        eyre::ensure!(
            attrs & FILE_ATTRIBUTE_REPARSE_POINT == 0,
            "reparse points are not permitted in artifact path"
        );
    }
    Ok(())
}

/// Validate that `path` is an existing regular file with no reparse points and return its uppercase SHA-256 hex digest.
///
/// # Errors
/// Fails on relative paths, reparse points, non-regular files, or I/O read failures.
pub fn verify_regular_file_and_hash(path: &Path) -> eyre::Result<String> {
    verify_no_reparse_points(path)?;
    let metadata = fs::symlink_metadata(path)?;
    eyre::ensure!(
        metadata.file_type().is_file(),
        "artifact path must be a regular file"
    );
    let mut file = File::open(path)?;
    let mut digest = Sha256::new();
    let mut buffer = [0_u8; 16 * 1024];
    loop {
        let count = file.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        digest.update(&buffer[..count]);
    }
    Ok(format!("{:X}", digest.finalize()))
}

/// Verify `path` is a regular non-reparse file whose SHA-256 matches `expected_hex` case-insensitively.
///
/// # Errors
/// Fails when `path` is invalid, unreadable, or its digest differs from `expected_hex`.
pub fn assert_expected_sha256(path: &Path, expected_hex: &str) -> eyre::Result<String> {
    eyre::ensure!(
        expected_hex.len() == 64 && expected_hex.bytes().all(|b| b.is_ascii_hexdigit()),
        "expected SHA-256 must be 64 hexadecimal characters"
    );
    let actual = verify_regular_file_and_hash(path)?;
    eyre::ensure!(
        actual.eq_ignore_ascii_case(expected_hex),
        "artifact SHA-256 mismatch"
    );
    Ok(actual)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::env;
    use uuid::Uuid;

    #[test]
    fn hashes_regular_file_and_enforces_exact_sha256_match() {
        let root = env::temp_dir().join(format!("teamy-sign-hash-{}", Uuid::new_v4()));
        fs::create_dir_all(&root).unwrap();
        let file = root.join("artifact.exe");
        fs::write(&file, b"synthetic executable bytes").unwrap();

        let digest = verify_regular_file_and_hash(&file).unwrap();
        assert_eq!(digest.len(), 64);
        assert_eq!(
            assert_expected_sha256(&file, &digest.to_ascii_lowercase()).unwrap(),
            digest
        );
        let _ = assert_expected_sha256(&file, &"0".repeat(64)).unwrap_err();
        let _ = verify_regular_file_and_hash(&root).unwrap_err();
        let _ = verify_no_reparse_points(Path::new("relative.exe")).unwrap_err();

        fs::remove_dir_all(&root).unwrap();
    }
}
