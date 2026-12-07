use super::user_setup::SetupError;
use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::System::StationsAndDesktops::GetProcessWindowStation;
use windows_sys::Win32::System::StationsAndDesktops::GetThreadDesktop;
use windows_sys::Win32::System::StationsAndDesktops::GetUserObjectInformationW;
use windows_sys::Win32::System::StationsAndDesktops::UOI_NAME;
use windows_sys::Win32::System::Threading::GetCurrentThreadId;

/// Non-secret desktop and window-station metadata for the calling thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesktopContext {
    pub window_station: String,
    pub thread_desktop: String,
}

/// Inspect the calling process's window station and thread desktop names.
#[must_use]
pub fn current() -> DesktopContext {
    // SAFETY: returns a borrowed handle to the current process's window station.
    let window_station_handle = unsafe { GetProcessWindowStation() };
    // SAFETY: returns the calling thread's numeric Win32 thread identifier.
    let thread_id = unsafe { GetCurrentThreadId() };
    // SAFETY: returns a borrowed handle to the calling thread's desktop.
    let desktop_handle = unsafe { GetThreadDesktop(thread_id) };
    DesktopContext {
        window_station: user_object_name(window_station_handle),
        thread_desktop: user_object_name(desktop_handle),
    }
}

/// Return true only when the caller belongs to the interactive user desktop (`WinSta0\Default`).
#[must_use]
pub fn is_interactive_default_desktop(window_station: &str, thread_desktop: &str) -> bool {
    window_station.eq_ignore_ascii_case("WinSta0") && thread_desktop.eq_ignore_ascii_case("Default")
}

/// Return true when the current thread runs on `WinSta0\Default`.
#[must_use]
pub fn is_current_interactive_default() -> bool {
    let context = current();
    is_interactive_default_desktop(&context.window_station, &context.thread_desktop)
}

/// Verify that the calling process runs on the interactive `WinSta0\Default` desktop.
///
/// # Errors
/// Returns [`SetupError::NonInteractiveDesktop`] when running in Session 0 or an isolated desktop.
pub fn ensure_interactive_desktop() -> eyre::Result<()> {
    eyre::ensure!(
        is_current_interactive_default(),
        SetupError::NonInteractiveDesktop
    );
    Ok(())
}

fn user_object_name(handle: HANDLE) -> String {
    if handle.is_null() {
        return "unavailable".into();
    }
    let mut text = [0_u16; 256];
    let mut needed = 0_u32;
    // SAFETY: buffer has 512 writable bytes and `handle` is a borrowed Win32 user-object handle.
    let ok = unsafe {
        GetUserObjectInformationW(
            handle,
            UOI_NAME,
            text.as_mut_ptr().cast(),
            512,
            &raw mut needed,
        ) != 0
    };
    if !ok {
        return "unavailable".into();
    }
    let end = text
        .iter()
        .position(|unit| *unit == 0)
        .unwrap_or(text.len());
    String::from_utf16_lossy(&text[..end])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_winsta0_default_counts_as_interactive_desktop() {
        assert!(is_interactive_default_desktop("WinSta0", "Default"));
        assert!(is_interactive_default_desktop("winsta0", "default"));
        assert!(!is_interactive_default_desktop(
            "WinSta0",
            "exebox-SYNTHETIC"
        ));
        assert!(!is_interactive_default_desktop("WinSta0", "Winlogon"));
        assert!(!is_interactive_default_desktop(
            "Service-0x0-3e7$",
            "Default"
        ));
        assert!(!is_interactive_default_desktop(
            "unavailable",
            "unavailable"
        ));
    }
}
