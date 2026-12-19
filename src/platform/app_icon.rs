use super::identity;
use std::ptr;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::GetSystemMetrics;
use windows_sys::Win32::UI::WindowsAndMessaging::HICON;
use windows_sys::Win32::UI::WindowsAndMessaging::IDI_APPLICATION;
use windows_sys::Win32::UI::WindowsAndMessaging::IMAGE_ICON;
use windows_sys::Win32::UI::WindowsAndMessaging::LR_SHARED;
use windows_sys::Win32::UI::WindowsAndMessaging::LoadIconW;
use windows_sys::Win32::UI::WindowsAndMessaging::LoadImageW;
use windows_sys::Win32::UI::WindowsAndMessaging::SM_CXICON;
use windows_sys::Win32::UI::WindowsAndMessaging::SM_CXSMICON;
use windows_sys::Win32::UI::WindowsAndMessaging::SM_CYICON;
use windows_sys::Win32::UI::WindowsAndMessaging::SM_CYSMICON;
use windows_sys::Win32::UI::WindowsAndMessaging::SYSTEM_METRICS_INDEX;

const MAIN_ICON_RESOURCE: &str = "main_icon";

/// Load the shared large (`SM_CXICON` x `SM_CYICON`) embedded application icon for taskbar and Alt+Tab.
///
/// The returned handle uses `LR_SHARED` (or `IDI_APPLICATION` fallback) and remains owned by Windows.
#[must_use]
pub(crate) fn load_large() -> HICON {
    load_metric(SM_CXICON, SM_CYICON)
}

/// Load the shared small (`SM_CXSMICON` x `SM_CYSMICON`) embedded application icon for the system tray and captions.
///
/// The returned handle uses `LR_SHARED` (or `IDI_APPLICATION` fallback) and remains owned by Windows.
#[must_use]
pub(crate) fn load_small() -> HICON {
    load_metric(SM_CXSMICON, SM_CYSMICON)
}

fn load_metric(width_metric: SYSTEM_METRICS_INDEX, height_metric: SYSTEM_METRICS_INDEX) -> HICON {
    // SAFETY: querying the current executable's module handle has no preconditions and returns a borrowed handle.
    let module = unsafe { GetModuleHandleW(ptr::null()) };
    if !module.is_null() {
        // SAFETY: querying standard icon dimensions has no side effects.
        let width = unsafe { GetSystemMetrics(width_metric) };
        // SAFETY: querying standard icon dimensions has no side effects.
        let height = unsafe { GetSystemMetrics(height_metric) };
        let resource_name = identity::wide(MAIN_ICON_RESOURCE);
        // SAFETY: `module` is the live executable module, `resource_name` is NUL-terminated UTF-16, and `LR_SHARED` keeps ownership in Windows.
        let icon = unsafe {
            LoadImageW(
                module,
                resource_name.as_ptr(),
                IMAGE_ICON,
                width,
                height,
                LR_SHARED,
            )
        };
        if !icon.is_null() {
            return icon;
        }
        tracing::warn!(
            resource = MAIN_ICON_RESOURCE,
            width,
            height,
            "Failed to load embedded application icon; falling back to system default"
        );
    }
    // SAFETY: loads the shared system application icon fallback owned by Windows.
    unsafe { LoadIconW(ptr::null_mut(), IDI_APPLICATION) }
}
