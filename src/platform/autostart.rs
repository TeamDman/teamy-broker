use super::identity;
use facet::Facet;
use std::env;
use std::path::Path;
use std::ptr;
use windows::Win32::System::Registry::HKEY as OwnedHkey;
use windows::core::Owned;
use windows_sys::Win32::Foundation::ERROR_FILE_NOT_FOUND;
use windows_sys::Win32::Foundation::ERROR_SUCCESS;
use windows_sys::Win32::System::Registry::HKEY;
use windows_sys::Win32::System::Registry::HKEY_CURRENT_USER;
use windows_sys::Win32::System::Registry::KEY_READ;
use windows_sys::Win32::System::Registry::KEY_SET_VALUE;
use windows_sys::Win32::System::Registry::REG_OPTION_NON_VOLATILE;
use windows_sys::Win32::System::Registry::REG_SZ;
use windows_sys::Win32::System::Registry::RegCreateKeyExW;
use windows_sys::Win32::System::Registry::RegDeleteValueW;
use windows_sys::Win32::System::Registry::RegOpenKeyExW;
use windows_sys::Win32::System::Registry::RegQueryValueExW;
use windows_sys::Win32::System::Registry::RegSetValueExW;

const RUN_SUBKEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_VALUE_NAME: &str = "teamy-broker";
const MAX_REGISTRY_COMMAND_BYTES: usize = 8192;

/// Non-secret report of current-user Windows sign-in auto-start registration.
#[derive(Debug, Facet, PartialEq, Eq)]
pub struct AutostartReport {
    pub enabled: bool,
    pub matches_current_executable: bool,
}

type OwnedRegKey = Owned<OwnedHkey>;

/// Format the quoted Windows `Run` command line for `executable`.
///
/// # Errors
/// Returns an error if the executable path is empty or contains quotes/NUL characters.
pub fn format_command(executable: &Path) -> eyre::Result<String> {
    let text = executable
        .to_str()
        .ok_or_else(|| eyre::eyre!("autostart executable path must be valid UTF-8"))?;
    eyre::ensure!(
        !text.trim().is_empty() && !text.contains('\0') && !text.contains('"'),
        "autostart executable path is invalid"
    );
    Ok(format!("\"{text}\" serve"))
}

/// Inspect current-user Windows sign-in auto-start state for the active executable.
///
/// # Errors
/// Returns an error if the current executable or registry key cannot be queried.
pub fn status_for_current_exe() -> eyre::Result<AutostartReport> {
    let exe =
        env::current_exe().map_err(|_redacted| eyre::eyre!("broker executable unavailable"))?;
    query_in_subkey(RUN_SUBKEY, RUN_VALUE_NAME, &exe)
}

/// Register the current executable in `HKCU\...\Run` so `teamy-broker serve` starts on sign-in.
///
/// # Errors
/// Returns an error if the current executable is invalid or registry write fails.
pub fn enable_for_current_exe() -> eyre::Result<AutostartReport> {
    let exe =
        env::current_exe().map_err(|_redacted| eyre::eyre!("broker executable unavailable"))?;
    set_in_subkey(RUN_SUBKEY, RUN_VALUE_NAME, &exe)
}

/// Remove `teamy-broker` from `HKCU\...\Run` (idempotent when already absent).
///
/// # Errors
/// Returns an error if deleting the value fails for reasons other than absence.
pub fn disable() -> eyre::Result<AutostartReport> {
    remove_from_subkey(RUN_SUBKEY, RUN_VALUE_NAME)
}

/// Toggle Windows sign-in auto-start for the current executable.
///
/// # Errors
/// Returns an error if querying or updating the registry fails.
pub fn toggle_for_current_exe() -> eyre::Result<AutostartReport> {
    let current = status_for_current_exe()?;
    if current.enabled && current.matches_current_executable {
        disable()
    } else {
        enable_for_current_exe()
    }
}

fn open_subkey(subkey: &str, access: u32) -> eyre::Result<Option<OwnedRegKey>> {
    let wide_subkey = identity::wide(subkey);
    let mut handle: HKEY = ptr::null_mut();
    // SAFETY: NUL-terminated subkey string and writable `HKEY` out-parameter stay live.
    let status = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            wide_subkey.as_ptr(),
            0,
            access,
            &raw mut handle,
        )
    };
    if status == ERROR_FILE_NOT_FOUND {
        return Ok(None);
    }
    eyre::ensure!(status == ERROR_SUCCESS, "autostart registry open failed");
    // SAFETY: successful `RegOpenKeyExW` transfers one owned registry handle.
    Ok(Some(unsafe { Owned::new(OwnedHkey(handle)) }))
}

fn create_subkey(subkey: &str, access: u32) -> eyre::Result<OwnedRegKey> {
    let wide_subkey = identity::wide(subkey);
    let mut handle: HKEY = ptr::null_mut();
    // SAFETY: NUL-terminated subkey string and writable `HKEY` out-parameter stay live.
    let status = unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            wide_subkey.as_ptr(),
            0,
            ptr::null(),
            REG_OPTION_NON_VOLATILE,
            access,
            ptr::null(),
            &raw mut handle,
            ptr::null_mut(),
        )
    };
    eyre::ensure!(status == ERROR_SUCCESS, "autostart registry open failed");
    // SAFETY: successful `RegCreateKeyExW` transfers one owned registry handle.
    Ok(unsafe { Owned::new(OwnedHkey(handle)) })
}

fn query_in_subkey(
    subkey: &str,
    value_name: &str,
    executable: &Path,
) -> eyre::Result<AutostartReport> {
    let Some(key) = open_subkey(subkey, KEY_READ)? else {
        return Ok(AutostartReport {
            enabled: false,
            matches_current_executable: false,
        });
    };
    let wide_name = identity::wide(value_name);
    let mut value_type = 0_u32;
    let mut byte_len = 0_u32;
    // SAFETY: probes required byte length for `REG_SZ` value on our owned registry handle.
    let probe = unsafe {
        RegQueryValueExW(
            key.0,
            wide_name.as_ptr(),
            ptr::null_mut(),
            &raw mut value_type,
            ptr::null_mut(),
            &raw mut byte_len,
        )
    };
    if probe == ERROR_FILE_NOT_FOUND {
        return Ok(AutostartReport {
            enabled: false,
            matches_current_executable: false,
        });
    }
    eyre::ensure!(probe == ERROR_SUCCESS, "autostart registry query failed");
    if value_type != REG_SZ || byte_len == 0 {
        return Ok(AutostartReport {
            enabled: true,
            matches_current_executable: false,
        });
    }
    let size = usize::try_from(byte_len)?;
    eyre::ensure!(
        size <= MAX_REGISTRY_COMMAND_BYTES,
        "autostart registry value too large"
    );
    let mut units = vec![0_u16; size.div_ceil(2)];
    let mut read_len = byte_len;
    // SAFETY: `units` has at least `read_len` writable bytes for our synchronous query.
    let read_status = unsafe {
        RegQueryValueExW(
            key.0,
            wide_name.as_ptr(),
            ptr::null_mut(),
            &raw mut value_type,
            units.as_mut_ptr().cast(),
            &raw mut read_len,
        )
    };
    eyre::ensure!(
        read_status == ERROR_SUCCESS,
        "autostart registry query failed"
    );
    let end = units
        .iter()
        .position(|unit| *unit == 0)
        .unwrap_or(units.len());
    let stored = String::from_utf16_lossy(&units[..end]);
    let expected = format_command(executable)?;
    Ok(AutostartReport {
        enabled: true,
        matches_current_executable: stored.eq_ignore_ascii_case(&expected),
    })
}

fn set_in_subkey(
    subkey: &str,
    value_name: &str,
    executable: &Path,
) -> eyre::Result<AutostartReport> {
    let command = format_command(executable)?;
    let key = create_subkey(subkey, KEY_SET_VALUE)?;
    let wide_name = identity::wide(value_name);
    let wide_value = identity::wide(&command);
    let byte_len = u32::try_from(wide_value.len() * 2)?;
    // SAFETY: NUL-terminated UTF-16 name and value buffers stay live for the synchronous write.
    let status = unsafe {
        RegSetValueExW(
            key.0,
            wide_name.as_ptr(),
            0,
            REG_SZ,
            wide_value.as_ptr().cast(),
            byte_len,
        )
    };
    eyre::ensure!(status == ERROR_SUCCESS, "autostart registry write failed");
    Ok(AutostartReport {
        enabled: true,
        matches_current_executable: true,
    })
}

fn remove_from_subkey(subkey: &str, value_name: &str) -> eyre::Result<AutostartReport> {
    let Some(key) = open_subkey(subkey, KEY_SET_VALUE)? else {
        return Ok(AutostartReport {
            enabled: false,
            matches_current_executable: false,
        });
    };
    let wide_name = identity::wide(value_name);
    // SAFETY: NUL-terminated value name stays live on our owned registry handle.
    let status = unsafe { RegDeleteValueW(key.0, wide_name.as_ptr()) };
    eyre::ensure!(
        status == ERROR_SUCCESS || status == ERROR_FILE_NOT_FOUND,
        "autostart registry delete failed"
    );
    Ok(AutostartReport {
        enabled: false,
        matches_current_executable: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use uuid::Uuid;
    use windows_sys::Win32::System::Registry::RegDeleteKeyW;

    #[test]
    fn format_command_quotes_executable_and_rejects_invalid_paths() {
        let formatted = format_command(Path::new(r"C:\Synthetic Tools\teamy-broker.exe")).unwrap();
        assert_eq!(formatted, r#""C:\Synthetic Tools\teamy-broker.exe" serve"#);
        let _ = format_command(Path::new("")).unwrap_err();
        let _ = format_command(Path::new("bad\"path.exe")).unwrap_err();
    }

    #[test]
    fn isolated_registry_subkey_roundtrips_enable_query_mismatch_and_disable() {
        let subkey = format!(r"Software\teamy-broker-test\autostart-{}", Uuid::new_v4());
        let first_exe = PathBuf::from(r"C:\Synthetic\v1\teamy-broker.exe");
        let second_exe = PathBuf::from(r"C:\Synthetic\v2\teamy-broker.exe");

        let before = query_in_subkey(&subkey, RUN_VALUE_NAME, &first_exe).unwrap();
        assert_eq!(
            before,
            AutostartReport {
                enabled: false,
                matches_current_executable: false,
            }
        );

        let enabled = set_in_subkey(&subkey, RUN_VALUE_NAME, &first_exe).unwrap();
        assert_eq!(
            enabled,
            AutostartReport {
                enabled: true,
                matches_current_executable: true,
            }
        );

        let matching = query_in_subkey(&subkey, RUN_VALUE_NAME, &first_exe).unwrap();
        assert_eq!(matching, enabled);

        let mismatched = query_in_subkey(&subkey, RUN_VALUE_NAME, &second_exe).unwrap();
        assert_eq!(
            mismatched,
            AutostartReport {
                enabled: true,
                matches_current_executable: false,
            }
        );

        let disabled = remove_from_subkey(&subkey, RUN_VALUE_NAME).unwrap();
        assert_eq!(disabled, before);
        assert_eq!(
            query_in_subkey(&subkey, RUN_VALUE_NAME, &first_exe).unwrap(),
            before
        );

        let wide_subkey = identity::wide(&subkey);
        // SAFETY: deletes only the synthetic test-only HKCU key created above.
        unsafe { RegDeleteKeyW(HKEY_CURRENT_USER, wide_subkey.as_ptr()) };
    }
}
