use super::app_icon;
use super::approval_dialog_context::ApprovalDialogContext;
use super::approval_dialog_model::APPROVE;
use super::approval_dialog_model::ApprovalButtonKind;
use super::approval_dialog_model::ApprovalDialogSpec;
use super::approval_dialog_model::ApprovalStatusBanner;
use super::approval_dialog_model::BannerTone;
use super::approval_dialog_model::CLOSED;
use super::approval_dialog_model::DENY;
use super::approval_dialog_model::DialogUiState;
use super::approval_dialog_model::FocusTarget;
use super::approval_dialog_outcome::ApprovalDialogOutcome;
use super::approval_secret_input;
use super::approval_window_layout::LOGICAL_WIDTH;
use super::approval_window_layout::WindowLayout;
use super::approval_window_paint;
use super::approval_window_theme::COLOR_BG;
use super::approval_window_theme::COLOR_INPUT_BG;
use super::approval_window_theme::COLOR_TEXT_PRIMARY;
use super::approval_window_theme::OwnedBrush;
use super::approval_window_theme::WindowFonts;
use super::approval_window_theme::mode_palette;
use super::extend_timeout_button_state::ExtendTimeoutButtonState;
use super::identity;
use crate::broker::approval_deadline::ApprovalDeadline;
use crate::broker::approval_deadline_snapshot::ApprovalDeadlineSnapshot;
use crate::broker::grants::ApprovalDuration;
use crate::broker::preferences::APPROVAL_DIALOG_EXTENSION_STEP_SECONDS;
use crate::broker::shared_preview::SharedPreview;
use crate::broker::work_guard::WorkGuard;
use crate::protocol::ApprovalPreviewDisposition;
use crate::protocol::ApprovalPreviewEventKind;
use crate::protocol::ApprovalPreviewResult;
use crate::protocol::FailureKind;
use crate::protocol::wire;
use std::cell::RefCell;
use std::mem;
use std::ptr;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::OnceLock;
use std::sync::atomic::AtomicBool;
use std::time::Duration;
use std::time::Instant;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Foundation::LPARAM;
use windows_sys::Win32::Foundation::LRESULT;
use windows_sys::Win32::Foundation::POINT;
use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Foundation::WPARAM;
use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
use windows_sys::Win32::Graphics::Gdi::BeginPaint;
use windows_sys::Win32::Graphics::Gdi::EndPaint;
use windows_sys::Win32::Graphics::Gdi::GetMonitorInfoW;
use windows_sys::Win32::Graphics::Gdi::HDC;
use windows_sys::Win32::Graphics::Gdi::HMONITOR;
use windows_sys::Win32::Graphics::Gdi::InvalidateRect;
use windows_sys::Win32::Graphics::Gdi::MONITOR_DEFAULTTONEAREST;
use windows_sys::Win32::Graphics::Gdi::MONITOR_DEFAULTTOPRIMARY;
use windows_sys::Win32::Graphics::Gdi::MONITORINFO;
use windows_sys::Win32::Graphics::Gdi::MonitorFromPoint;
use windows_sys::Win32::Graphics::Gdi::MonitorFromWindow;
use windows_sys::Win32::Graphics::Gdi::PAINTSTRUCT;
use windows_sys::Win32::Graphics::Gdi::ScreenToClient;
use windows_sys::Win32::Graphics::Gdi::SetBkColor;
use windows_sys::Win32::Graphics::Gdi::SetTextColor;
use windows_sys::Win32::Graphics::Gdi::UpdateWindow;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::GetCurrentProcessId;
use windows_sys::Win32::System::Threading::GetStartupInfoW;
use windows_sys::Win32::System::Threading::STARTUPINFOW;
use windows_sys::Win32::UI::Controls::WM_MOUSELEAVE;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetKeyState;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::SetCapture;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::TME_LEAVE;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::TRACKMOUSEEVENT;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::TrackMouseEvent;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::VK_END;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::VK_HOME;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::VK_LEFT;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::VK_RETURN;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::VK_RIGHT;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::VK_SHIFT;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::VK_SPACE;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::VK_TAB;
use windows_sys::Win32::UI::WindowsAndMessaging::CREATESTRUCTW;
use windows_sys::Win32::UI::WindowsAndMessaging::CS_HREDRAW;
use windows_sys::Win32::UI::WindowsAndMessaging::CS_VREDRAW;
use windows_sys::Win32::UI::WindowsAndMessaging::CreateWindowExW;
use windows_sys::Win32::UI::WindowsAndMessaging::DefWindowProcW;
use windows_sys::Win32::UI::WindowsAndMessaging::DestroyWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::DispatchMessageW;
use windows_sys::Win32::UI::WindowsAndMessaging::GWLP_USERDATA;
use windows_sys::Win32::UI::WindowsAndMessaging::GetCursorPos;
use windows_sys::Win32::UI::WindowsAndMessaging::GetMessageW;
use windows_sys::Win32::UI::WindowsAndMessaging::GetWindowLongPtrW;
use windows_sys::Win32::UI::WindowsAndMessaging::HTCLIENT;
#[cfg(test)]
use windows_sys::Win32::UI::WindowsAndMessaging::HWND_BOTTOM;
use windows_sys::Win32::UI::WindowsAndMessaging::IDC_ARROW;
use windows_sys::Win32::UI::WindowsAndMessaging::IDC_HAND;
use windows_sys::Win32::UI::WindowsAndMessaging::KillTimer;
use windows_sys::Win32::UI::WindowsAndMessaging::LoadCursorW;
use windows_sys::Win32::UI::WindowsAndMessaging::MSG;
use windows_sys::Win32::UI::WindowsAndMessaging::PostQuitMessage;
use windows_sys::Win32::UI::WindowsAndMessaging::RegisterClassExW;
#[cfg(not(test))]
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOW;
use windows_sys::Win32::UI::WindowsAndMessaging::SWP_NOACTIVATE;
use windows_sys::Win32::UI::WindowsAndMessaging::SWP_NOMOVE;
#[cfg(test)]
use windows_sys::Win32::UI::WindowsAndMessaging::SWP_NOSIZE;
use windows_sys::Win32::UI::WindowsAndMessaging::SWP_NOZORDER;
#[cfg(test)]
use windows_sys::Win32::UI::WindowsAndMessaging::SWP_SHOWWINDOW;
use windows_sys::Win32::UI::WindowsAndMessaging::SetCursor;
use windows_sys::Win32::UI::WindowsAndMessaging::SetTimer;
use windows_sys::Win32::UI::WindowsAndMessaging::SetWindowLongPtrW;
use windows_sys::Win32::UI::WindowsAndMessaging::SetWindowPos;
#[cfg(not(test))]
use windows_sys::Win32::UI::WindowsAndMessaging::ShowWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::TranslateMessage;
use windows_sys::Win32::UI::WindowsAndMessaging::WM_CLOSE;
use windows_sys::Win32::UI::WindowsAndMessaging::WM_COMMAND;
use windows_sys::Win32::UI::WindowsAndMessaging::WM_CREATE;
use windows_sys::Win32::UI::WindowsAndMessaging::WM_CTLCOLOREDIT;
use windows_sys::Win32::UI::WindowsAndMessaging::WM_DESTROY;
use windows_sys::Win32::UI::WindowsAndMessaging::WM_DPICHANGED;
use windows_sys::Win32::UI::WindowsAndMessaging::WM_ERASEBKGND;
use windows_sys::Win32::UI::WindowsAndMessaging::WM_KEYDOWN;
use windows_sys::Win32::UI::WindowsAndMessaging::WM_LBUTTONDOWN;
use windows_sys::Win32::UI::WindowsAndMessaging::WM_LBUTTONUP;
use windows_sys::Win32::UI::WindowsAndMessaging::WM_MOUSEMOVE;
use windows_sys::Win32::UI::WindowsAndMessaging::WM_NCCREATE;
use windows_sys::Win32::UI::WindowsAndMessaging::WM_NCDESTROY;
use windows_sys::Win32::UI::WindowsAndMessaging::WM_PAINT;
use windows_sys::Win32::UI::WindowsAndMessaging::WM_SETCURSOR;
use windows_sys::Win32::UI::WindowsAndMessaging::WM_TIMER;
use windows_sys::Win32::UI::WindowsAndMessaging::WNDCLASSEXW;
use windows_sys::Win32::UI::WindowsAndMessaging::WS_CAPTION;
#[cfg(not(test))]
use windows_sys::Win32::UI::WindowsAndMessaging::WS_EX_APPWINDOW;
use windows_sys::Win32::UI::WindowsAndMessaging::WS_EX_DLGMODALFRAME;
#[cfg(test)]
use windows_sys::Win32::UI::WindowsAndMessaging::WS_EX_NOACTIVATE;
#[cfg(test)]
use windows_sys::Win32::UI::WindowsAndMessaging::WS_EX_TOOLWINDOW;
#[cfg(not(test))]
use windows_sys::Win32::UI::WindowsAndMessaging::WS_EX_TOPMOST;
use windows_sys::Win32::UI::WindowsAndMessaging::WS_OVERLAPPED;
use windows_sys::Win32::UI::WindowsAndMessaging::WS_SYSMENU;

const WINDOW_CLASS_NAME: &str = "TeamyBrokerApprovalWindow";
const TIMER_ID: usize = 1;
/// 15 ms aligns inside Windows' 15.625 ms tick cadence for smooth ~64 Hz progress bar animation.
const TIMER_INTERVAL_MS: u32 = 15;
const DWMWA_USE_IMMERSIVE_DARK_MODE: u32 = 20;
const DWMWA_WINDOW_CORNER_PREFERENCE: u32 = 33;
const DWMWA_BORDER_COLOR: u32 = 34;
const DWMWA_CAPTION_COLOR: u32 = 35;
const DWMWA_TEXT_COLOR: u32 = 36;
const DWMWCP_ROUND: u32 = 2;
const EN_SETFOCUS: u16 = 0x0100;
const EN_KILLFOCUS: u16 = 0x0200;

const WINDOW_STYLE: u32 = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU;
#[cfg(not(test))]
const WINDOW_EX_STYLE: u32 = WS_EX_APPWINDOW | WS_EX_DLGMODALFRAME | WS_EX_TOPMOST;
#[cfg(test)]
const WINDOW_EX_STYLE: u32 = WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_DLGMODALFRAME;

#[link(name = "user32")]
unsafe extern "system" {
    fn GetDpiForWindow(hwnd: HWND) -> u32;
    fn AdjustWindowRectExForDpi(
        rect: *mut RECT,
        style: u32,
        menu: i32,
        ex_style: u32,
        dpi: u32,
    ) -> i32;
}

struct WindowMutState {
    ui: DialogUiState,
    fonts: WindowFonts,
    layout: WindowLayout,
    shown_at: Option<Instant>,
    selected: i32,
    closing: bool,
    tracking_mouse: bool,
    last_countdown_secs: u64,
    last_elapsed_secs: u64,
    last_extension_count: u32,
    last_extension_added_secs: u64,
    last_approve_arming_secs: u64,
    last_deny_arming_secs: u64,
    last_progress_subpixel: (i32, u8),
}

struct WindowRuntime<'a> {
    spec: &'a ApprovalDialogSpec,
    context: &'a ApprovalDialogContext<'a>,
    edit_bg_brush: OwnedBrush,
    inner: RefCell<WindowMutState>,
}

fn ensure_window_class() -> bool {
    static REGISTERED: OnceLock<bool> = OnceLock::new();
    *REGISTERED.get_or_init(|| {
        let class_name = identity::wide(WINDOW_CLASS_NAME);
        // SAFETY: queries this executable's HINSTANCE handle.
        let instance = unsafe { GetModuleHandleW(ptr::null()) };
        // SAFETY: loads the standard system arrow cursor.
        let cursor = unsafe { LoadCursorW(ptr::null_mut(), IDC_ARROW) };
        let wc = WNDCLASSEXW {
            cbSize: u32::try_from(mem::size_of::<WNDCLASSEXW>()).unwrap_or(0),
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: instance,
            hIcon: app_icon::load_large(),
            hCursor: cursor,
            hbrBackground: ptr::null_mut(),
            lpszMenuName: ptr::null(),
            lpszClassName: class_name.as_ptr(),
            hIconSm: app_icon::load_small(),
        };
        // SAFETY: `wc` and `class_name` stay live for synchronous registration.
        unsafe { RegisterClassExW(&raw const wc) != 0 }
    })
}

fn apply_dwm_chrome(hwnd: HWND, spec: &ApprovalDialogSpec) {
    let border = mode_palette(spec.mode).window_border;
    for (attribute, value) in [
        (DWMWA_USE_IMMERSIVE_DARK_MODE, 1_u32),
        (DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND),
        (DWMWA_BORDER_COLOR, border),
        (DWMWA_CAPTION_COLOR, COLOR_BG),
        (DWMWA_TEXT_COLOR, COLOR_TEXT_PRIMARY),
    ] {
        // SAFETY: applies documented 4-byte DWM visual attribute to our owned top-level window.
        let _ = unsafe { DwmSetWindowAttribute(hwnd, attribute, (&raw const value).cast(), 4) };
    }
}

fn target_monitor_workarea() -> RECT {
    let mut cursor = POINT { x: 0, y: 0 };
    // SAFETY: reads cursor position to select the user's active monitor.
    let monitor = if unsafe { GetCursorPos(&raw mut cursor) } != 0 {
        // SAFETY: selects nearest monitor to cursor point.
        unsafe { MonitorFromPoint(cursor, MONITOR_DEFAULTTONEAREST) }
    } else {
        // SAFETY: falls back to primary monitor when cursor is unavailable.
        unsafe { MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY) }
    };
    monitor_workarea(monitor)
}

fn window_monitor_workarea(hwnd: HWND) -> RECT {
    // SAFETY: selects nearest monitor for our owned window.
    let monitor = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
    monitor_workarea(monitor)
}

fn monitor_workarea(monitor: HMONITOR) -> RECT {
    let mut info = MONITORINFO {
        cbSize: u32::try_from(mem::size_of::<MONITORINFO>()).unwrap_or(0),
        rcMonitor: RECT::default(),
        rcWork: RECT {
            left: 0,
            top: 0,
            right: 1280,
            bottom: 800,
        },
        dwFlags: 0,
    };
    if !monitor.is_null() {
        // SAFETY: initialized `MONITORINFO` stays live for synchronous query.
        let _ = unsafe { GetMonitorInfoW(monitor, &raw mut info) };
    }
    info.rcWork
}

fn outer_size_for_client(client_w: i32, client_h: i32, dpi: u32) -> (i32, i32) {
    let mut bounds = RECT {
        left: 0,
        top: 0,
        right: client_w,
        bottom: client_h,
    };
    // SAFETY: computes window frame size for our exact style and DPI.
    let _ =
        unsafe { AdjustWindowRectExForDpi(&raw mut bounds, WINDOW_STYLE, 0, WINDOW_EX_STYLE, dpi) };
    (bounds.right - bounds.left, bounds.bottom - bounds.top)
}

fn centered_origin(work: RECT, outer_w: i32, outer_h: i32) -> (i32, i32) {
    let work_w = (work.right - work.left).max(outer_w);
    let work_h = (work.bottom - work.top).max(outer_h);
    let x = work.left + (work_w - outer_w) / 2;
    let y = work.top + (work_h - outer_h) / 2;
    (x.max(work.left), y.max(work.top))
}

fn query_dpi(hwnd: HWND) -> u32 {
    // SAFETY: queries DPI of our owned live window.
    let dpi = unsafe { GetDpiForWindow(hwnd) };
    if dpi == 0 { 96 } else { dpi }
}

fn invalidate(hwnd: HWND) {
    // SAFETY: marks our owned window client area for double-buffered repaint.
    unsafe { InvalidateRect(hwnd, ptr::null(), 0) };
}

fn invalidate_rect(hwnd: HWND, area: RECT) {
    // SAFETY: marks only a sub-rectangle of our owned window for lightweight repaint.
    unsafe { InvalidateRect(hwnd, &raw const area, 0) };
}

fn runtime_from_hwnd<'a>(hwnd: HWND) -> Option<&'a WindowRuntime<'a>> {
    // SAFETY: reads our own `GWLP_USERDATA` slot from our owned window.
    let ptr_val = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) };
    if ptr_val == 0 {
        return None;
    }
    // SAFETY: pointer was installed in `WM_NCCREATE` and cleared in `WM_NCDESTROY` while stack frame is live.
    Some(unsafe { &*(ptr_val as *const WindowRuntime<'a>) })
}

fn close_window_with_selection(hwnd: HWND, runtime: &WindowRuntime<'_>, selection: i32) {
    let already_closing = {
        let mut state = runtime.inner.borrow_mut();
        if state.closing {
            true
        } else {
            state.closing = true;
            state.selected = selection;
            false
        }
    };
    if already_closing {
        return;
    }
    if let Some(handle) = *runtime.context.secret_input.lock().expect("input lock") {
        approval_secret_input::clear(handle);
    }
    // SAFETY: destroys only our owned modal approval window.
    unsafe { DestroyWindow(hwnd) };
}

fn activate_button(hwnd: HWND, runtime: &WindowRuntime<'_>, kind: ApprovalButtonKind) {
    if !runtime.inner.borrow().ui.is_button_enabled(kind) {
        return;
    }
    let button_id = kind.id();
    let mut should_close = true;
    if let Some(shared) = &runtime.context.shared {
        match kind {
            ApprovalButtonKind::Approve if shared.is_credential() => {
                let selected_duration = runtime.inner.borrow().ui.selected_duration;
                shared.request_provider_with_duration(selected_duration);
                update_after_provider_request(runtime, shared);
                invalidate(hwnd);
                should_close = false;
            }
            ApprovalButtonKind::Approve => {
                shared.resolve(ApprovalPreviewDisposition::ApprovedTest);
            }
            ApprovalButtonKind::Supply => {
                let supplied = {
                    let handle = *runtime.context.secret_input.lock().expect("input lock");
                    handle.is_some_and(|h| {
                        approval_secret_input::read(h).is_some_and(|bytes| shared.supply(bytes))
                    })
                };
                if !supplied {
                    show_supply_rejected_banner(hwnd, runtime, shared.synthetic_fixture());
                    should_close = false;
                }
            }
            ApprovalButtonKind::Deny => {
                shared.resolve(ApprovalPreviewDisposition::DeniedTest);
            }
        }
    }

    if should_close {
        runtime.context.record(
            hwnd,
            ApprovalPreviewEventKind::ButtonClicked,
            Some(button_id),
        );
        close_window_with_selection(hwnd, runtime, button_id);
    }
}

fn update_after_provider_request(runtime: &WindowRuntime<'_>, shared: &SharedPreview) {
    let mut state = runtime.inner.borrow_mut();
    state
        .ui
        .set_button_enabled(ApprovalButtonKind::Approve, false);
    let _ = state.ui.sync_shared_feedback(shared);
}

fn show_supply_rejected_banner(hwnd: HWND, runtime: &WindowRuntime<'_>, synthetic_fixture: bool) {
    let text = if synthetic_fixture {
        "Enter teamy-fixture-input-v1 or deny."
    } else {
        "Entered value was empty or rejected."
    };
    let mut state = runtime.inner.borrow_mut();
    state.ui.status_banner = Some(ApprovalStatusBanner {
        tone: BannerTone::Warning,
        text: text.into(),
    });
    let dpi = state.layout.dpi;
    state.layout = WindowLayout::compute(runtime.spec, &state.ui, dpi, &state.fonts);
    drop(state);
    sync_window_geometry_to_layout(hwnd, runtime, false);
    invalidate(hwnd);
}

fn sync_window_geometry_to_layout(hwnd: HWND, runtime: &WindowRuntime<'_>, recenter: bool) {
    let (client_w, client_h, dpi, edit_rect, edit_font) = {
        let state = runtime.inner.borrow();
        (
            state.layout.client_width,
            state.layout.client_height,
            state.layout.dpi,
            state.layout.supply_edit_rect,
            state.fonts.mono.0,
        )
    };
    let (outer_w, outer_h) = outer_size_for_client(client_w, client_h, dpi);
    let (x, y, flags) = if recenter {
        let work = window_monitor_workarea(hwnd);
        let (cx, cy) = centered_origin(work, outer_w, outer_h);
        (cx, cy, SWP_NOZORDER | SWP_NOACTIVATE)
    } else {
        (0, 0, SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOMOVE)
    };
    // SAFETY: resizes/positions only our owned custom approval window.
    let _ = unsafe { SetWindowPos(hwnd, ptr::null_mut(), x, y, outer_w, outer_h, flags) };
    if let (Some(edit_hwnd), Some(area)) = (
        *runtime.context.secret_input.lock().expect("input lock"),
        edit_rect,
    ) {
        approval_secret_input::reposition(edit_hwnd, area, edit_font);
    }
}

fn handle_timer(hwnd: HWND, runtime: &WindowRuntime<'_>) {
    let now = Instant::now();
    let deadline_snap = runtime.context.state.deadline_snapshot();
    let elapsed_ms = usize::try_from(
        now.saturating_duration_since(deadline_snap.started_instant)
            .as_millis(),
    )
    .unwrap_or(usize::MAX);
    let can_extend = runtime.context.state.can_extend_timeout()
        && runtime
            .context
            .shared
            .as_ref()
            .is_none_or(|shared| shared.can_extend_deadline());

    let (full_repaint, progress_rect_to_repaint, needs_relayout, just_armed) = {
        let mut state = runtime.inner.borrow_mut();
        let prev_can_extend = state.ui.extend_timeout.is_enabled();
        state.ui.sync_deadline(&deadline_snap, now, can_extend);
        let visible_micros = state.shown_at.map_or(0, |shown| {
            u64::try_from(shown.elapsed().as_micros()).unwrap_or(u64::MAX)
        });
        state.ui.update_visible_elapsed_us(visible_micros);
        let secs = state.ui.countdown_seconds();
        let elapsed_secs = state.ui.elapsed_secs;
        let extension_count = state.ui.extension_count;
        let extension_added_secs = state.ui.extension_added_secs;
        let approve_arming_secs = state.ui.approve_arming_seconds();
        let deny_arming_secs = state.ui.deny_arming_seconds();
        let track_w =
            state.layout.progress_track_rect.right - state.layout.progress_track_rect.left;
        let subpixel = state.ui.progress_subpixel(track_w);
        let armed_now = (state.last_approve_arming_secs > 0 && approve_arming_secs == 0)
            || (state.last_deny_arming_secs > 0 && deny_arming_secs == 0);
        let mut full = secs != state.last_countdown_secs
            || elapsed_secs != state.last_elapsed_secs
            || extension_count != state.last_extension_count
            || extension_added_secs != state.last_extension_added_secs
            || approve_arming_secs != state.last_approve_arming_secs
            || deny_arming_secs != state.last_deny_arming_secs
            || prev_can_extend != state.ui.extend_timeout.is_enabled();
        let progress_changed = subpixel != state.last_progress_subpixel;
        state.last_countdown_secs = secs;
        state.last_elapsed_secs = elapsed_secs;
        state.last_extension_count = extension_count;
        state.last_extension_added_secs = extension_added_secs;
        state.last_approve_arming_secs = approve_arming_secs;
        state.last_deny_arming_secs = deny_arming_secs;
        state.last_progress_subpixel = subpixel;
        let mut relayout = false;
        if let Some(shared) = &runtime.context.shared
            && state.ui.sync_shared_feedback(shared)
        {
            let dpi = state.layout.dpi;
            state.layout = WindowLayout::compute(runtime.spec, &state.ui, dpi, &state.fonts);
            relayout = true;
            full = true;
        }
        let strip = (!full && progress_changed).then_some(state.layout.progress_track_rect);
        (full, strip, relayout, armed_now)
    };
    if needs_relayout {
        sync_window_geometry_to_layout(hwnd, runtime, false);
    }
    if just_armed && sync_hover_from_cursor(hwnd, runtime) {
        let _ = handle_set_cursor(runtime, isize::try_from(HTCLIENT).unwrap_or(1));
    }

    let shared_resolved = runtime
        .context
        .shared
        .as_ref()
        .is_some_and(|shared| shared.outcome().is_some());
    let deadline_or_cancel = shared_resolved
        || runtime.context.state.on_timer(elapsed_ms, || {
            runtime.context.present_and_request_attention(hwnd);
        });
    if deadline_or_cancel {
        runtime
            .context
            .record(hwnd, ApprovalPreviewEventKind::DeadlineOrCancellation, None);
        close_window_with_selection(hwnd, runtime, DENY);
        return;
    }
    if full_repaint {
        invalidate(hwnd);
    } else if let Some(strip) = progress_rect_to_repaint {
        invalidate_rect(hwnd, strip);
    }
}

fn activate_extend_timeout(hwnd: HWND, runtime: &WindowRuntime<'_>) {
    let step = Duration::from_secs(APPROVAL_DIALOG_EXTENSION_STEP_SECONDS);
    let added = if let Some(shared) = &runtime.context.shared {
        shared.extend_deadline(step)
    } else {
        runtime.context.state.extend_timeout(step)
    };
    let now = Instant::now();
    let deadline_snap = runtime.context.state.deadline_snapshot();
    let can_extend = runtime.context.state.can_extend_timeout()
        && runtime
            .context
            .shared
            .as_ref()
            .is_none_or(|shared| shared.can_extend_deadline());
    let mut state = runtime.inner.borrow_mut();
    state.ui.sync_deadline(&deadline_snap, now, can_extend);
    let track_w = state.layout.progress_track_rect.right - state.layout.progress_track_rect.left;
    state.last_countdown_secs = state.ui.countdown_seconds();
    state.last_elapsed_secs = state.ui.elapsed_secs;
    state.last_extension_count = state.ui.extension_count;
    state.last_extension_added_secs = state.ui.extension_added_secs;
    state.last_progress_subpixel = state.ui.progress_subpixel(track_w);
    drop(state);
    if !added.is_zero() || !can_extend {
        invalidate(hwnd);
    }
}

fn toggle_row_reveal_and_relayout(hwnd: HWND, runtime: &WindowRuntime<'_>, row_index: usize) {
    let height_changed = {
        let mut state = runtime.inner.borrow_mut();
        if !state.ui.toggle_row_reveal(row_index) {
            return;
        }
        let prev_height = state.layout.client_height;
        let dpi = state.layout.dpi;
        state.layout = WindowLayout::compute(runtime.spec, &state.ui, dpi, &state.fonts);
        state.layout.client_height != prev_height
    };
    if height_changed {
        sync_window_geometry_to_layout(hwnd, runtime, false);
    }
    invalidate(hwnd);
}

fn sync_hover_from_cursor(hwnd: HWND, runtime: &WindowRuntime<'_>) -> bool {
    let mut cursor = POINT { x: 0, y: 0 };
    // SAFETY: reads current desktop cursor coordinates.
    if unsafe { GetCursorPos(&raw mut cursor) } == 0 {
        return false;
    }
    // SAFETY: maps cursor point into our owned window's client coordinates.
    if unsafe { ScreenToClient(hwnd, &raw mut cursor) } == 0 {
        return false;
    }
    let mut state = runtime.inner.borrow_mut();
    let hovered = state
        .layout
        .hit_test_button(cursor.x, cursor.y)
        .filter(|kind| state.ui.is_button_enabled(*kind));
    let hovered_duration = state
        .ui
        .is_duration_selector_enabled()
        .then(|| state.layout.hit_test_duration_pill(cursor.x, cursor.y))
        .flatten();
    let hovered_reveal = state.layout.hit_test_row_reveal(cursor.x, cursor.y);
    let over_extend = state.layout.hit_test_extend_timeout(cursor.x, cursor.y);
    let _ = state.ui.extend_timeout.set_hovered(over_extend);
    let hovered_extend = state.ui.extend_timeout.is_hovered();
    state.ui.hovered = hovered;
    state.ui.hovered_duration = hovered_duration;
    state.ui.hovered_reveal = hovered_reveal;
    hovered.is_some() || hovered_duration.is_some() || hovered_reveal.is_some() || hovered_extend
}

fn handle_dpi_changed(hwnd: HWND, runtime: &WindowRuntime<'_>, wparam: WPARAM, lparam: LPARAM) {
    let new_dpi = u32::try_from(wparam & 0xFFFF).unwrap_or(96).max(72);
    let (client_w, client_h, edit_rect, edit_font) = {
        let mut state = runtime.inner.borrow_mut();
        state.fonts = WindowFonts::for_dpi(new_dpi);
        state.layout = WindowLayout::compute(runtime.spec, &state.ui, new_dpi, &state.fonts);
        (
            state.layout.client_width,
            state.layout.client_height,
            state.layout.supply_edit_rect,
            state.fonts.mono.0,
        )
    };
    let (outer_w, outer_h) = outer_size_for_client(client_w, client_h, new_dpi);
    let (x, y) = if lparam != 0 {
        // SAFETY: `WM_DPICHANGED` passes a live suggested `RECT` pointer in `lparam`.
        let suggested = unsafe { *(lparam as *const RECT) };
        (suggested.left, suggested.top)
    } else {
        centered_origin(window_monitor_workarea(hwnd), outer_w, outer_h)
    };
    // SAFETY: updates position and DPI-scaled size of our owned window.
    let _ = unsafe {
        SetWindowPos(
            hwnd,
            ptr::null_mut(),
            x,
            y,
            outer_w,
            outer_h,
            SWP_NOZORDER | SWP_NOACTIVATE,
        )
    };
    if let (Some(edit_hwnd), Some(area)) = (
        *runtime.context.secret_input.lock().expect("input lock"),
        edit_rect,
    ) {
        approval_secret_input::reposition(edit_hwnd, area, edit_font);
    }
    invalidate(hwnd);
}

fn point_from_lparam(lparam: LPARAM) -> (i32, i32) {
    let bits = lparam.cast_unsigned();
    let x = i32::from(u16::try_from(bits & 0xFFFF).unwrap_or(0).cast_signed());
    let y = i32::from(
        u16::try_from((bits >> 16) & 0xFFFF)
            .unwrap_or(0)
            .cast_signed(),
    );
    (x, y)
}

fn handle_paint(hwnd: HWND, runtime: &WindowRuntime<'_>) {
    let mut ps = PAINTSTRUCT::default();
    // SAFETY: begins painting our owned window with a live writable `PAINTSTRUCT`.
    let hdc = unsafe { BeginPaint(hwnd, &raw mut ps) };
    let state = runtime.inner.borrow();
    let track = state.layout.progress_track_rect;
    let progress_only = ps.rcPaint.left >= track.left
        && ps.rcPaint.top >= track.top
        && ps.rcPaint.right <= track.right
        && ps.rcPaint.bottom <= track.bottom;
    if progress_only {
        approval_window_paint::paint_progress_strip(hdc, runtime.spec, &state.ui, &state.layout);
    } else {
        approval_window_paint::paint(hdc, runtime.spec, &state.ui, &state.layout, &state.fonts);
    }
    drop(state);
    // SAFETY: finishes painting paired with `BeginPaint` above.
    unsafe { EndPaint(hwnd, &raw const ps) };
}

fn handle_mouse_move(hwnd: HWND, runtime: &WindowRuntime<'_>, lparam: LPARAM) {
    let (x, y) = point_from_lparam(lparam);
    let (changed, start_tracking) = {
        let mut state = runtime.inner.borrow_mut();
        let next_hover = state
            .layout
            .hit_test_button(x, y)
            .filter(|kind| state.ui.is_button_enabled(*kind));
        let next_duration_hover = state
            .ui
            .is_duration_selector_enabled()
            .then(|| state.layout.hit_test_duration_pill(x, y))
            .flatten();
        let next_reveal_hover = state.layout.hit_test_row_reveal(x, y);
        let over_extend = state.layout.hit_test_extend_timeout(x, y);
        let extend_changed = state.ui.extend_timeout.set_hovered(over_extend);
        let changed = state.ui.hovered != next_hover
            || state.ui.hovered_duration != next_duration_hover
            || state.ui.hovered_reveal != next_reveal_hover
            || extend_changed;
        state.ui.hovered = next_hover;
        state.ui.hovered_duration = next_duration_hover;
        state.ui.hovered_reveal = next_reveal_hover;
        let start = !state.tracking_mouse;
        state.tracking_mouse = true;
        (changed, start)
    };
    if start_tracking {
        let mut track = TRACKMOUSEEVENT {
            cbSize: u32::try_from(mem::size_of::<TRACKMOUSEEVENT>()).unwrap_or(0),
            dwFlags: TME_LEAVE,
            hwndTrack: hwnd,
            dwHoverTime: 0,
        };
        // SAFETY: requests `WM_MOUSELEAVE` for our owned window.
        unsafe { TrackMouseEvent(&raw mut track) };
    }
    if changed {
        invalidate(hwnd);
    }
}

fn handle_mouse_down(hwnd: HWND, runtime: &WindowRuntime<'_>, lparam: LPARAM) {
    let (x, y) = point_from_lparam(lparam);
    let (hit_button, hit_duration, hit_reveal, hit_extend) = {
        let mut state = runtime.inner.borrow_mut();
        if state.ui.extend_timeout.is_enabled() && state.layout.hit_test_extend_timeout(x, y) {
            state.ui.extend_timeout = ExtendTimeoutButtonState::Pressed;
            state.ui.focused = FocusTarget::ExtendTimeout;
            (None, false, None, true)
        } else if let Some(row_index) = state.layout.hit_test_row_reveal(x, y) {
            state.ui.focused = FocusTarget::RowReveal(row_index);
            (None, false, Some(row_index), false)
        } else {
            let pill = state
                .ui
                .is_duration_selector_enabled()
                .then(|| state.layout.hit_test_duration_pill(x, y))
                .flatten();
            if let Some(duration) = pill {
                let _ = state.ui.select_duration(duration);
                state.ui.focused = FocusTarget::DurationSelector;
                (None, true, None, false)
            } else {
                let hit = state
                    .layout
                    .hit_test_button(x, y)
                    .filter(|kind| state.ui.is_button_enabled(*kind));
                if let Some(kind) = hit {
                    state.ui.pressed = Some(kind);
                    state.ui.focused = FocusTarget::Button(kind);
                }
                (hit, false, None, false)
            }
        }
    };
    if hit_extend {
        // SAFETY: keeps keyboard focus on our owned window when pressing +30s.
        unsafe { SetFocus(hwnd) };
        // SAFETY: captures mouse until release on our owned window.
        unsafe { SetCapture(hwnd) };
        invalidate(hwnd);
    } else if let Some(row_index) = hit_reveal {
        // SAFETY: keeps keyboard focus on our owned window when toggling an inline Show/Hide pill.
        unsafe { SetFocus(hwnd) };
        toggle_row_reveal_and_relayout(hwnd, runtime, row_index);
    } else if hit_duration {
        // SAFETY: keeps keyboard focus on our owned window when selecting a consent duration pill.
        unsafe { SetFocus(hwnd) };
        invalidate(hwnd);
    } else if hit_button.is_some() {
        // SAFETY: returns keyboard focus to our owned window when clicking a custom button.
        unsafe { SetFocus(hwnd) };
        // SAFETY: captures mouse until release on our owned window.
        unsafe { SetCapture(hwnd) };
        invalidate(hwnd);
    }
}

fn handle_mouse_up(hwnd: HWND, runtime: &WindowRuntime<'_>, lparam: LPARAM) {
    let (x, y) = point_from_lparam(lparam);
    let (activated_button, activated_extend) = {
        let mut state = runtime.inner.borrow_mut();
        let was_pressed_extend = state.ui.extend_timeout.is_pressed();
        let over_extend = state.layout.hit_test_extend_timeout(x, y);
        if was_pressed_extend {
            state.ui.extend_timeout = if over_extend {
                ExtendTimeoutButtonState::Hovered
            } else {
                ExtendTimeoutButtonState::Idle
            };
        }
        let pressed = state.ui.pressed.take();
        let hit_extend = was_pressed_extend && state.ui.extend_timeout.is_enabled() && over_extend;
        let hit = state
            .layout
            .hit_test_button(x, y)
            .filter(|kind| state.ui.is_button_enabled(*kind));
        (pressed.filter(|kind| hit == Some(*kind)), hit_extend)
    };
    // SAFETY: releases mouse capture owned by this window.
    unsafe { ReleaseCapture() };
    if activated_extend {
        activate_extend_timeout(hwnd, runtime);
    } else if let Some(kind) = activated_button {
        activate_button(hwnd, runtime, kind);
    } else {
        invalidate(hwnd);
    }
}

fn handle_set_cursor(runtime: &WindowRuntime<'_>, lparam: LPARAM) -> bool {
    let hit_test = u32::try_from(lparam.cast_unsigned() & 0xFFFF).unwrap_or(0);
    if hit_test != HTCLIENT {
        return false;
    }
    let over_enabled = {
        let state = runtime.inner.borrow();
        state
            .ui
            .hovered
            .is_some_and(|kind| state.ui.is_button_enabled(kind))
            || (state.ui.is_duration_selector_enabled() && state.ui.hovered_duration.is_some())
            || state.ui.hovered_reveal.is_some()
            || state.ui.extend_timeout.is_hovered()
            || state.ui.extend_timeout.is_pressed()
    };
    let cursor_id = if over_enabled { IDC_HAND } else { IDC_ARROW };
    // SAFETY: loads standard system arrow/hand cursor.
    let cursor = unsafe { LoadCursorW(ptr::null_mut(), cursor_id) };
    // SAFETY: updates mouse cursor while over our client area.
    unsafe { SetCursor(cursor) };
    true
}

fn handle_command(hwnd: HWND, runtime: &WindowRuntime<'_>, wparam: WPARAM) {
    let control_id = wparam & 0xFFFF;
    let notify = u16::try_from((wparam >> 16) & 0xFFFF).unwrap_or(0);
    if control_id == approval_secret_input::SECRET_INPUT_CONTROL_ID {
        if notify == EN_SETFOCUS {
            runtime.inner.borrow_mut().ui.focused = FocusTarget::SecretInput;
            invalidate(hwnd);
        } else if notify == EN_KILLFOCUS {
            invalidate(hwnd);
        }
    }
}

fn handle_destroy(hwnd: HWND, runtime: &WindowRuntime<'_>) {
    // SAFETY: removes the timer owned by this window.
    unsafe { KillTimer(hwnd, TIMER_ID) };
    if let Some(handle) = runtime
        .context
        .secret_input
        .lock()
        .expect("input lock")
        .take()
    {
        approval_secret_input::clear(handle);
    }
    runtime
        .context
        .record(hwnd, ApprovalPreviewEventKind::Destroyed, None);
    runtime.context.state.destroyed();
    // SAFETY: exits this modal window's message loop cleanly.
    unsafe { PostQuitMessage(0) };
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_NCCREATE {
        if lparam != 0 {
            // SAFETY: `WM_NCCREATE` supplies a live `CREATESTRUCTW` pointer in `lparam`.
            let create = unsafe { &*(lparam as *const CREATESTRUCTW) };
            // SAFETY: stores our stack-owned `WindowRuntime` pointer in our window's user-data slot.
            unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, create.lpCreateParams as isize) };
        }
        // SAFETY: forwards standard non-client creation to Win32.
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }
    if msg == WM_NCDESTROY {
        // SAFETY: clears user-data pointer before final teardown so no message can dangle.
        unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0) };
        // SAFETY: forwards standard non-client destruction to Win32.
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }

    let Some(runtime) = runtime_from_hwnd(hwnd) else {
        // SAFETY: forwards early/late messages with no bound runtime to Win32.
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    };

    match msg {
        WM_CREATE => {
            runtime.context.state.created();
            runtime
                .context
                .record(hwnd, ApprovalPreviewEventKind::Created, None);
            // SAFETY: installs a 15 ms tick timer owned by this approval window.
            unsafe { SetTimer(hwnd, TIMER_ID, TIMER_INTERVAL_MS, None) };
            0
        }
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            handle_paint(hwnd, runtime);
            0
        }
        WM_CTLCOLOREDIT => {
            let hdc = wparam as HDC;
            // SAFETY: sets dark-theme text color for our owned masked edit control.
            unsafe { SetTextColor(hdc, COLOR_TEXT_PRIMARY) };
            // SAFETY: sets dark-theme background color for our owned masked edit control.
            unsafe { SetBkColor(hdc, COLOR_INPUT_BG) };
            runtime.edit_bg_brush.0 as LRESULT
        }
        WM_COMMAND => {
            handle_command(hwnd, runtime, wparam);
            0
        }
        WM_SETCURSOR if handle_set_cursor(runtime, lparam) => 1,
        WM_MOUSEMOVE => {
            handle_mouse_move(hwnd, runtime, lparam);
            0
        }
        WM_MOUSELEAVE => {
            let changed = {
                let mut state = runtime.inner.borrow_mut();
                state.tracking_mouse = false;
                let extend_changed = state.ui.extend_timeout.clear_pointer();
                state.ui.hovered.take().is_some()
                    || state.ui.hovered_duration.take().is_some()
                    || state.ui.hovered_reveal.take().is_some()
                    || state.ui.pressed.take().is_some()
                    || extend_changed
            };
            if changed {
                invalidate(hwnd);
            }
            0
        }
        WM_LBUTTONDOWN => {
            handle_mouse_down(hwnd, runtime, lparam);
            0
        }
        WM_LBUTTONUP => {
            handle_mouse_up(hwnd, runtime, lparam);
            0
        }
        WM_TIMER => {
            if wparam == TIMER_ID {
                handle_timer(hwnd, runtime);
            }
            0
        }
        WM_DPICHANGED => {
            handle_dpi_changed(hwnd, runtime, wparam, lparam);
            0
        }
        WM_CLOSE => {
            close_window_with_selection(hwnd, runtime, CLOSED);
            0
        }
        WM_DESTROY => {
            handle_destroy(hwnd, runtime);
            0
        }
        _ => {
            // SAFETY: forwards all unhandled messages to Win32 default handler.
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
    }
}

fn handle_modal_keydown(hwnd: HWND, runtime: &WindowRuntime<'_>, msg: &MSG) -> bool {
    let vk = u16::try_from(msg.wParam).unwrap_or(0);
    let is_repeat = (msg.lParam.cast_unsigned() & (1 << 30)) != 0;
    if vk == VK_ESCAPE {
        close_window_with_selection(hwnd, runtime, CLOSED);
        return true;
    }
    if vk == VK_TAB {
        // SAFETY: queries Shift modifier key state for Shift+Tab traversal.
        let shift = unsafe { GetKeyState(i32::from(VK_SHIFT)) } < 0;
        let next = runtime.inner.borrow_mut().ui.advance_focus(shift);
        focus_target(hwnd, runtime, next);
        return true;
    }
    if vk == VK_RETURN {
        if is_repeat {
            return true;
        }
        let target = runtime.inner.borrow().ui.focused;
        match target {
            FocusTarget::ExtendTimeout => {
                activate_extend_timeout(hwnd, runtime);
            }
            FocusTarget::RowReveal(row_index) => {
                toggle_row_reveal_and_relayout(hwnd, runtime, row_index);
            }
            FocusTarget::DurationSelector => {
                // Deliberately ignore Enter while choosing a duration so selection never triggers consent.
            }
            FocusTarget::SecretInput => activate_button(hwnd, runtime, ApprovalButtonKind::Supply),
            FocusTarget::Button(kind) => activate_button(hwnd, runtime, kind),
        }
        return true;
    }
    if msg.hwnd == hwnd && vk == VK_SPACE {
        let target = runtime.inner.borrow().ui.focused;
        if target == FocusTarget::ExtendTimeout {
            if !is_repeat {
                activate_extend_timeout(hwnd, runtime);
            }
            return true;
        }
        if let FocusTarget::RowReveal(row_index) = target {
            if !is_repeat {
                toggle_row_reveal_and_relayout(hwnd, runtime, row_index);
            }
            return true;
        }
        if let FocusTarget::Button(kind) = target {
            if !is_repeat {
                activate_button(hwnd, runtime, kind);
            }
            return true;
        }
        if target == FocusTarget::DurationSelector {
            return true;
        }
    }
    if msg.hwnd == hwnd && (vk == VK_LEFT || vk == VK_RIGHT) {
        let focused = runtime.inner.borrow().ui.focused;
        if focused == FocusTarget::DurationSelector {
            if runtime.inner.borrow_mut().ui.step_duration(vk == VK_LEFT) {
                invalidate(hwnd);
            }
            return true;
        }
        let next = runtime.inner.borrow_mut().ui.advance_focus(vk == VK_LEFT);
        focus_target(hwnd, runtime, next);
        return true;
    }
    if msg.hwnd == hwnd && (vk == VK_HOME || vk == VK_END) {
        let focused = runtime.inner.borrow().ui.focused;
        if focused == FocusTarget::DurationSelector {
            let changed = if vk == VK_HOME {
                runtime.inner.borrow_mut().ui.select_first_duration()
            } else {
                runtime.inner.borrow_mut().ui.select_last_duration()
            };
            if changed {
                invalidate(hwnd);
            }
            return true;
        }
    }
    false
}

fn focus_target(hwnd: HWND, runtime: &WindowRuntime<'_>, target: FocusTarget) {
    match target {
        FocusTarget::SecretInput => {
            if let Some(edit) = *runtime.context.secret_input.lock().expect("input lock") {
                // SAFETY: moves focus to our owned child password control.
                unsafe { SetFocus(edit as HWND) };
            }
        }
        FocusTarget::ExtendTimeout
        | FocusTarget::RowReveal(_)
        | FocusTarget::DurationSelector
        | FocusTarget::Button(_) => {
            // SAFETY: returns focus to our owned top-level approval window.
            unsafe { SetFocus(hwnd) };
        }
    }
    invalidate(hwnd);
}

fn prepare_and_run_modal(hwnd: HWND, runtime: &WindowRuntime<'_>) {
    let actual_dpi = query_dpi(hwnd);
    let supply_edit_spec = {
        let mut inner = runtime.inner.borrow_mut();
        if actual_dpi != inner.layout.dpi {
            inner.fonts = WindowFonts::for_dpi(actual_dpi);
            inner.layout = WindowLayout::compute(runtime.spec, &inner.ui, actual_dpi, &inner.fonts);
        }
        (inner.layout.supply_edit_rect, inner.fonts.mono.0)
    };

    if runtime.spec.show_supply_section {
        let created = supply_edit_spec
            .0
            .and_then(|area| approval_secret_input::create_at(hwnd, area, supply_edit_spec.1));
        *runtime.context.secret_input.lock().expect("input lock") = created;
        if created.is_none() {
            let mut inner = runtime.inner.borrow_mut();
            inner.ui.has_secret_input = false;
            inner
                .ui
                .set_button_enabled(ApprovalButtonKind::Supply, false);
        }
    }

    apply_dwm_chrome(hwnd, runtime.spec);
    sync_window_geometry_to_layout(hwnd, runtime, true);

    #[cfg(not(test))]
    // SAFETY: displays our owned custom approval window on the current thread.
    unsafe {
        ShowWindow(hwnd, SW_SHOW)
    };
    #[cfg(test)]
    // SAFETY: displays our owned test window at the bottom of Z-order without stealing focus or popping topmost.
    unsafe {
        SetWindowPos(
            hwnd,
            HWND_BOTTOM,
            0,
            0,
            0,
            0,
            SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
        )
    };
    // SAFETY: forces immediate initial double-buffered paint before entering loop.
    unsafe { UpdateWindow(hwnd) };
    // Start the configured approve/deny button cooldown timers only once visible on screen.
    runtime.inner.borrow_mut().shown_at = Some(Instant::now());
    #[cfg(not(test))]
    // SAFETY: places initial keyboard focus on the window (where Deny is the default target).
    unsafe {
        SetFocus(hwnd)
    };

    let mut msg = MSG::default();
    loop {
        // SAFETY: reads queued messages for this thread's modal approval window.
        let status = unsafe { GetMessageW(&raw mut msg, ptr::null_mut(), 0, 0) };
        if status <= 0 {
            break;
        }
        if msg.message == WM_KEYDOWN && handle_modal_keydown(hwnd, runtime, &msg) {
            continue;
        }
        // SAFETY: translates virtual-key messages for this modal loop.
        unsafe { TranslateMessage(&raw const msg) };
        // SAFETY: dispatches queued message to our window or child edit control.
        unsafe { DispatchMessageW(&raw const msg) };
    }
}

fn initial_window_state(
    spec: &ApprovalDialogSpec,
    initial_deadline: &ApprovalDeadlineSnapshot,
    can_extend: bool,
) -> WindowMutState {
    let fonts = WindowFonts::for_dpi(96);
    let mut ui = DialogUiState::new(spec, spec.show_supply_section);
    ui.sync_deadline(initial_deadline, Instant::now(), can_extend);
    let layout = WindowLayout::compute(spec, &ui, 96, &fonts);
    let track_w = layout.progress_track_rect.right - layout.progress_track_rect.left;
    let subpixel = ui.progress_subpixel(track_w);
    let approve_arming_secs = ui.approve_arming_seconds();
    let deny_arming_secs = ui.deny_arming_seconds();
    let countdown_secs = ui.countdown_seconds();
    let elapsed_secs = ui.elapsed_secs;
    let extension_count = ui.extension_count;
    let extension_added_secs = ui.extension_added_secs;
    WindowMutState {
        ui,
        fonts,
        layout,
        shown_at: None,
        selected: DENY,
        closing: false,
        tracking_mouse: false,
        last_countdown_secs: countdown_secs,
        last_elapsed_secs: elapsed_secs,
        last_extension_count: extension_count,
        last_extension_added_secs: extension_added_secs,
        last_approve_arming_secs: approve_arming_secs,
        last_deny_arming_secs: deny_arming_secs,
        last_progress_subpixel: subpixel,
    }
}

pub(crate) fn show_shared(
    spec: &ApprovalDialogSpec,
    pid: u32,
    cancel: &Arc<AtomicBool>,
    work: Option<WorkGuard>,
    preview: bool,
    shared: Option<Arc<SharedPreview>>,
    authoritative_deadline: Option<Arc<ApprovalDeadline>>,
) -> eyre::Result<ApprovalDialogOutcome> {
    let started = Instant::now();
    let deadline = if let Some(shared_ref) = &shared {
        shared_ref.deadline()
    } else if let Some(external) = authoritative_deadline {
        external
    } else {
        Arc::new(ApprovalDeadline::standard_dialog_at(started)?)
    };
    let initial_deadline = deadline.snapshot();
    let started_unix_ms = initial_deadline.started_unix_ms;
    let state = super::approval_dialog_state::ApprovalDialogState::with_deadline(
        work,
        Arc::clone(cancel),
        deadline,
    );
    let can_extend = state.can_extend_timeout()
        && shared
            .as_ref()
            .is_none_or(|item| item.can_extend_deadline());
    let context = ApprovalDialogContext {
        state: &state,
        secret_input: Mutex::new(None),
        shared,
        attention: super::approval_attention::DialogAttention::default(),
        presentation: super::approval_presentation::DialogPresentation::default(),
        presentation_outcome: Mutex::new(None),
        events: preview.then(|| Mutex::new(Vec::new())),
        outcome: Mutex::new(None),
    };

    if !ensure_window_class() {
        return finish(
            context,
            DENY,
            ApprovalDuration::Once15m,
            -1,
            started_unix_ms,
            pid,
            preview,
        );
    }

    let runtime = WindowRuntime {
        spec,
        context: &context,
        edit_bg_brush: OwnedBrush::solid(COLOR_INPUT_BG),
        inner: RefCell::new(initial_window_state(spec, &initial_deadline, can_extend)),
    };

    let class_name = identity::wide(WINDOW_CLASS_NAME);
    let window_title = identity::wide(&spec.window_title);
    let workarea = target_monitor_workarea();
    // SAFETY: queries this executable's HINSTANCE handle.
    let instance = unsafe { GetModuleHandleW(ptr::null()) };
    // SAFETY: all wide strings and `runtime` stay live until the window is destroyed below.
    let hwnd = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE,
            class_name.as_ptr(),
            window_title.as_ptr(),
            WINDOW_STYLE,
            workarea.left + 40,
            workarea.top + 40,
            LOGICAL_WIDTH,
            400,
            ptr::null_mut(),
            ptr::null_mut(),
            instance,
            (&raw const runtime).cast(),
        )
    };
    if hwnd.is_null() {
        return finish(
            context,
            DENY,
            ApprovalDuration::Once15m,
            -1,
            started_unix_ms,
            pid,
            preview,
        );
    }

    prepare_and_run_modal(hwnd, &runtime);
    let (selected, selected_duration) = {
        let inner = runtime.inner.borrow();
        let duration = if inner.selected == APPROVE {
            inner.ui.selected_duration
        } else {
            ApprovalDuration::Once15m
        };
        (inner.selected, duration)
    };
    finish(
        context,
        selected,
        selected_duration,
        0,
        started_unix_ms,
        pid,
        preview,
    )
}

fn finish(
    context: ApprovalDialogContext<'_>,
    selected: i32,
    selected_duration: ApprovalDuration,
    hresult: i32,
    started_unix_ms: u64,
    pid: u32,
    preview: bool,
) -> eyre::Result<ApprovalDialogOutcome> {
    let validation = context.state.result(selected == APPROVE);
    let cancelled = validation.as_ref().is_err_and(|error| {
        error.downcast_ref::<FailureKind>() == Some(&FailureKind::RequestCancelled)
    });
    let disposition = disposition(
        cancelled,
        validation.is_err() && !cancelled,
        hresult,
        selected,
    );
    let duration = if disposition == ApprovalPreviewDisposition::ApprovedTest {
        selected_duration
    } else {
        ApprovalDuration::Once15m
    };
    let (broker_executable, broker_sha256) = if preview {
        super::approval_preview_identity::executable()
    } else {
        (String::new(), None)
    };
    let events = context
        .events
        .map_or_default(|events| events.into_inner().expect("preview event lock"));
    // SAFETY: obtains this process's public numeric PID.
    let broker_pid = unsafe { GetCurrentProcessId() };
    let mut startup = STARTUPINFOW::default();
    // SAFETY: initialized writable structure receives only this process's startup metadata.
    unsafe { GetStartupInfoW(&raw mut startup) };
    Ok(ApprovalDialogOutcome {
        preview: ApprovalPreviewResult {
            disposition,
            started_unix_ms,
            finished_unix_ms: wire::unix_ms()?,
            broker_pid,
            connected_client_pid: pid,
            broker_executable,
            broker_sha256,
            task_dialog_hresult: hresult,
            selected_button: selected,
            startup_flags: startup.dwFlags,
            startup_show_window: startup.wShowWindow,
            presentation: context
                .presentation_outcome
                .into_inner()
                .expect("preview presentation lock"),
            attention: context
                .outcome
                .into_inner()
                .expect("preview attention lock"),
            events,
        },
        duration,
    })
}

pub(crate) fn disposition(
    cancelled: bool,
    timed_out: bool,
    hresult: i32,
    selected: i32,
) -> ApprovalPreviewDisposition {
    if cancelled {
        ApprovalPreviewDisposition::Cancelled
    } else if timed_out {
        ApprovalPreviewDisposition::TimedOut
    } else if hresult < 0 {
        ApprovalPreviewDisposition::Unavailable
    } else if selected == APPROVE {
        ApprovalPreviewDisposition::ApprovedTest
    } else if selected == DENY {
        ApprovalPreviewDisposition::DeniedTest
    } else {
        ApprovalPreviewDisposition::Closed
    }
}

#[cfg(test)]
#[path = "approval_dialog_tests.rs"]
mod tests;
