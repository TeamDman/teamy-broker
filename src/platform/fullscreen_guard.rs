#[cfg(not(test))]
use std::mem;
use windows_sys::Win32::Foundation::RECT;
#[cfg(not(test))]
use windows_sys::Win32::Graphics::Gdi::GetMonitorInfoW;
#[cfg(not(test))]
use windows_sys::Win32::Graphics::Gdi::MONITOR_DEFAULTTONEAREST;
#[cfg(not(test))]
use windows_sys::Win32::Graphics::Gdi::MONITORINFO;
#[cfg(not(test))]
use windows_sys::Win32::Graphics::Gdi::MonitorFromWindow;
#[cfg(not(test))]
use windows_sys::Win32::UI::Shell::QUERY_USER_NOTIFICATION_STATE;
use windows_sys::Win32::UI::Shell::QUNS_BUSY;
use windows_sys::Win32::UI::Shell::QUNS_PRESENTATION_MODE;
use windows_sys::Win32::UI::Shell::QUNS_RUNNING_D3D_FULL_SCREEN;
#[cfg(not(test))]
use windows_sys::Win32::UI::Shell::SHQueryUserNotificationState;
#[cfg(not(test))]
use windows_sys::Win32::UI::WindowsAndMessaging::GWL_STYLE;
#[cfg(not(test))]
use windows_sys::Win32::UI::WindowsAndMessaging::GetClassNameW;
#[cfg(not(test))]
use windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
#[cfg(not(test))]
use windows_sys::Win32::UI::WindowsAndMessaging::GetWindowLongW;
#[cfg(not(test))]
use windows_sys::Win32::UI::WindowsAndMessaging::GetWindowRect;
#[cfg(not(test))]
use windows_sys::Win32::UI::WindowsAndMessaging::IsWindowVisible;
use windows_sys::Win32::UI::WindowsAndMessaging::WS_CAPTION;

/// Pixel tolerance on each monitor edge when detecting borderless fullscreen windows.
const MONITOR_EDGE_TOLERANCE_PX: i32 = 2;

/// Windows shell, desktop, and broker window classes excluded from borderless fullscreen detection.
const EXCLUDED_WINDOW_CLASSES: &[&str] = &[
    "Progman",
    "WorkerW",
    "Shell_TrayWnd",
    "Shell_SecondaryTrayWnd",
    "Windows.UI.Core.CoreWindow",
    "TeamyBrokerApprovalWindow",
];

/// Classification of whether the user is currently in a fullscreen game or presentation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FullscreenGameState {
    NotFullscreen,
    ExclusiveFullscreen,
    BorderlessFullscreen,
    BusyOrPresentation,
}

impl FullscreenGameState {
    /// Returns `true` when desktop approval popups should be suppressed to avoid disrupting
    /// an active fullscreen game or presentation.
    #[must_use]
    pub const fn is_fullscreen(self) -> bool {
        !matches!(self, Self::NotFullscreen)
    }
}

/// Maps a Win32 `QUERY_USER_NOTIFICATION_STATE` value to [`FullscreenGameState`].
#[must_use]
pub const fn classify_quns(state: i32) -> FullscreenGameState {
    match state {
        QUNS_RUNNING_D3D_FULL_SCREEN => FullscreenGameState::ExclusiveFullscreen,
        QUNS_BUSY | QUNS_PRESENTATION_MODE => FullscreenGameState::BusyOrPresentation,
        _ => FullscreenGameState::NotFullscreen,
    }
}

/// Classifies a foreground window's geometry, style, and class name for borderless fullscreen.
///
/// Returns [`FullscreenGameState::BorderlessFullscreen`] only when:
/// - `class_name` is non-empty and not a Windows shell, desktop, or broker approval class,
/// - `window_rect` covers the full `monitor_rect` (including taskbar area) within `<= 2` px on
///   all four edges, and
/// - the window does not carry the full `WS_CAPTION` titlebar style.
#[must_use]
pub fn classify_foreground_window(
    window_rect: RECT,
    monitor_rect: RECT,
    style: u32,
    class_name: &str,
) -> FullscreenGameState {
    if class_name.is_empty()
        || EXCLUDED_WINDOW_CLASSES
            .iter()
            .any(|excluded| class_name.eq_ignore_ascii_case(excluded))
    {
        return FullscreenGameState::NotFullscreen;
    }
    if monitor_rect.right <= monitor_rect.left
        || monitor_rect.bottom <= monitor_rect.top
        || window_rect.right <= window_rect.left
        || window_rect.bottom <= window_rect.top
    {
        return FullscreenGameState::NotFullscreen;
    }
    if (style & WS_CAPTION) == WS_CAPTION {
        return FullscreenGameState::NotFullscreen;
    }
    let covers_monitor = window_rect.left
        <= monitor_rect.left.saturating_add(MONITOR_EDGE_TOLERANCE_PX)
        && window_rect.top <= monitor_rect.top.saturating_add(MONITOR_EDGE_TOLERANCE_PX)
        && window_rect.right >= monitor_rect.right.saturating_sub(MONITOR_EDGE_TOLERANCE_PX)
        && window_rect.bottom
            >= monitor_rect
                .bottom
                .saturating_sub(MONITOR_EDGE_TOLERANCE_PX);
    if covers_monitor {
        FullscreenGameState::BorderlessFullscreen
    } else {
        FullscreenGameState::NotFullscreen
    }
}

/// Detects whether an exclusive fullscreen game, presentation, or borderless fullscreen window
/// is currently active on the user's desktop.
///
/// Under `#[cfg(test)]`, always returns [`FullscreenGameState::NotFullscreen`] so unit tests
/// never flake based on whatever happens to be on the developer's monitor.
#[cfg(test)]
#[must_use]
pub const fn detect_fullscreen_game() -> FullscreenGameState {
    FullscreenGameState::NotFullscreen
}

/// Detects whether an exclusive fullscreen game, presentation, or borderless fullscreen window
/// is currently active on the user's desktop.
#[cfg(not(test))]
#[must_use]
pub fn detect_fullscreen_game() -> FullscreenGameState {
    let mut quns: QUERY_USER_NOTIFICATION_STATE = 0;
    // SAFETY: `quns` is a valid aligned stack destination for the Shell notification query.
    let hr = unsafe { SHQueryUserNotificationState(&raw mut quns) };
    if hr >= 0 {
        let state = classify_quns(quns);
        if state.is_fullscreen() {
            return state;
        }
    }

    // SAFETY: queries the current foreground window handle; borrowed handle must not be closed.
    let hwnd = unsafe { GetForegroundWindow() };
    if hwnd.is_null() {
        return FullscreenGameState::NotFullscreen;
    }
    // SAFETY: queries visibility of the foreground window handle.
    if unsafe { IsWindowVisible(hwnd) } == 0 {
        return FullscreenGameState::NotFullscreen;
    }

    let mut window_rect = RECT::default();
    // SAFETY: `window_rect` is a valid writable `RECT` for the synchronous Win32 query.
    if unsafe { GetWindowRect(hwnd, &raw mut window_rect) } == 0 {
        return FullscreenGameState::NotFullscreen;
    }

    // SAFETY: returns a borrowed `HMONITOR` for the monitor nearest to `hwnd`.
    let monitor = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
    if monitor.is_null() {
        return FullscreenGameState::NotFullscreen;
    }
    let mut monitor_info = MONITORINFO {
        cbSize: u32::try_from(mem::size_of::<MONITORINFO>()).unwrap_or(0),
        ..MONITORINFO::default()
    };
    // SAFETY: `monitor_info` has its `cbSize` initialized and stays live through the query.
    if unsafe { GetMonitorInfoW(monitor, &raw mut monitor_info) } == 0 {
        return FullscreenGameState::NotFullscreen;
    }

    // SAFETY: reads the window style flags for `hwnd`.
    let style = unsafe { GetWindowLongW(hwnd, GWL_STYLE) }.cast_unsigned();

    let mut class_buf = [0_u16; 256];
    let class_cap = i32::try_from(class_buf.len()).unwrap_or(0);
    // SAFETY: `class_buf` has `class_cap` UTF-16 code units of writable storage.
    let written = unsafe { GetClassNameW(hwnd, class_buf.as_mut_ptr(), class_cap) };
    if written <= 0 {
        return FullscreenGameState::NotFullscreen;
    }
    let Ok(len) = usize::try_from(written) else {
        return FullscreenGameState::NotFullscreen;
    };
    let class_name = String::from_utf16_lossy(&class_buf[..len.min(class_buf.len())]);

    classify_foreground_window(window_rect, monitor_info.rcMonitor, style, &class_name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::UI::Shell::QUNS_ACCEPTS_NOTIFICATIONS;
    use windows_sys::Win32::UI::Shell::QUNS_APP;
    use windows_sys::Win32::UI::Shell::QUNS_NOT_PRESENT;
    use windows_sys::Win32::UI::Shell::QUNS_QUIET_TIME;
    use windows_sys::Win32::UI::WindowsAndMessaging::WS_BORDER;
    use windows_sys::Win32::UI::WindowsAndMessaging::WS_MAXIMIZE;
    use windows_sys::Win32::UI::WindowsAndMessaging::WS_OVERLAPPEDWINDOW;
    use windows_sys::Win32::UI::WindowsAndMessaging::WS_POPUP;
    use windows_sys::Win32::UI::WindowsAndMessaging::WS_VISIBLE;

    fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT {
            left,
            top,
            right,
            bottom,
        }
    }

    #[test]
    fn classify_quns_distinguishes_exclusive_busy_and_normal_states() {
        assert_eq!(
            classify_quns(QUNS_RUNNING_D3D_FULL_SCREEN),
            FullscreenGameState::ExclusiveFullscreen
        );
        assert!(FullscreenGameState::ExclusiveFullscreen.is_fullscreen());

        assert_eq!(
            classify_quns(QUNS_BUSY),
            FullscreenGameState::BusyOrPresentation
        );
        assert_eq!(
            classify_quns(QUNS_PRESENTATION_MODE),
            FullscreenGameState::BusyOrPresentation
        );
        assert!(FullscreenGameState::BusyOrPresentation.is_fullscreen());

        for normal in [
            QUNS_NOT_PRESENT,
            QUNS_ACCEPTS_NOTIFICATIONS,
            QUNS_QUIET_TIME,
            QUNS_APP,
            0,
            99,
        ] {
            assert_eq!(classify_quns(normal), FullscreenGameState::NotFullscreen);
            assert!(!classify_quns(normal).is_fullscreen());
        }
    }

    #[test]
    fn classify_foreground_window_detects_borderless_fullscreen_within_tolerance() {
        let monitor = rect(0, 0, 2560, 1440);
        let borderless_style = WS_POPUP | WS_VISIBLE;

        // Exact monitor bounds
        assert_eq!(
            classify_foreground_window(monitor, monitor, borderless_style, "UnrealWindow"),
            FullscreenGameState::BorderlessFullscreen
        );
        // Slightly overhanging bounds (e.g. multi-monitor or DPI rounding)
        assert_eq!(
            classify_foreground_window(
                rect(-1, -1, 2561, 1441),
                monitor,
                borderless_style,
                "SDL_app"
            ),
            FullscreenGameState::BorderlessFullscreen
        );
        // Within 2 px inset tolerance on all edges
        assert_eq!(
            classify_foreground_window(
                rect(2, 2, 2558, 1438),
                monitor,
                borderless_style | WS_BORDER,
                "UnityWndClass"
            ),
            FullscreenGameState::BorderlessFullscreen
        );
        // Secondary monitor with negative coordinates
        let left_monitor = rect(-1920, 0, 0, 1080);
        assert_eq!(
            classify_foreground_window(left_monitor, left_monitor, borderless_style, "GLFW30"),
            FullscreenGameState::BorderlessFullscreen
        );
    }

    #[test]
    fn classify_foreground_window_rejects_captioned_partial_and_shell_windows() {
        let monitor = rect(0, 0, 2560, 1440);
        let borderless_style = WS_POPUP | WS_VISIBLE;

        // Ordinary maximized window with titlebar covering full monitor is NOT borderless fullscreen.
        assert_eq!(
            classify_foreground_window(
                monitor,
                monitor,
                WS_OVERLAPPEDWINDOW | WS_MAXIMIZE | WS_VISIBLE,
                "Chrome_WidgetWin_1"
            ),
            FullscreenGameState::NotFullscreen
        );
        assert_eq!(
            classify_foreground_window(monitor, monitor, WS_CAPTION, "ApplicationFrameWindow"),
            FullscreenGameState::NotFullscreen
        );

        // Window stopping above the taskbar fails bottom edge coverage.
        assert_eq!(
            classify_foreground_window(
                rect(0, 0, 2560, 1392),
                monitor,
                borderless_style,
                "UnrealWindow"
            ),
            FullscreenGameState::NotFullscreen
        );

        // Window 3 px shy of any edge fails tolerance.
        for shy in [
            rect(3, 0, 2560, 1440),
            rect(0, 3, 2560, 1440),
            rect(0, 0, 2557, 1440),
            rect(0, 0, 2560, 1437),
        ] {
            assert_eq!(
                classify_foreground_window(shy, monitor, borderless_style, "UnrealWindow"),
                FullscreenGameState::NotFullscreen
            );
        }

        // Shell, desktop, and broker approval classes are always excluded.
        for excluded in [
            "Progman",
            "progman",
            "WorkerW",
            "Shell_TrayWnd",
            "Shell_SecondaryTrayWnd",
            "Windows.UI.Core.CoreWindow",
            "TeamyBrokerApprovalWindow",
            "",
        ] {
            assert_eq!(
                classify_foreground_window(monitor, monitor, borderless_style, excluded),
                FullscreenGameState::NotFullscreen,
                "expected {excluded:?} to be excluded"
            );
        }

        // Degenerate rects never classify as fullscreen.
        assert_eq!(
            classify_foreground_window(
                rect(0, 0, 0, 0),
                rect(0, 0, 0, 0),
                borderless_style,
                "UnrealWindow"
            ),
            FullscreenGameState::NotFullscreen
        );
    }

    #[test]
    fn detect_fullscreen_game_is_deterministic_in_tests() {
        assert_eq!(detect_fullscreen_game(), FullscreenGameState::NotFullscreen);
    }
}
