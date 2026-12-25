use super::app_icon;
use super::autostart;
use super::identity;
use super::tray_console;
use super::tray_console::ConsoleMode;
use crate::broker::engine::Engine;
use crate::log_buffer::LOG_BUFFER;
use crate::log_buffer::LogBuffer;
use crate::paths::AppHome;
use std::ffi::c_void;
use std::mem;
use std::process::Command;
use std::ptr;
use std::sync::Arc;
use std::sync::OnceLock;
use std::sync::atomic::Ordering;
use std::sync::mpsc::SyncSender;
use std::sync::mpsc::sync_channel;
use std::thread;
use std::thread::JoinHandle;
use tokio::runtime::Handle;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Foundation::LPARAM;
use windows_sys::Win32::Foundation::LRESULT;
use windows_sys::Win32::Foundation::POINT;
use windows_sys::Win32::Foundation::WPARAM;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Shell::NIF_ICON;
use windows_sys::Win32::UI::Shell::NIF_MESSAGE;
use windows_sys::Win32::UI::Shell::NIF_TIP;
use windows_sys::Win32::UI::Shell::NIM_ADD;
use windows_sys::Win32::UI::Shell::NIM_DELETE;
use windows_sys::Win32::UI::Shell::NIM_MODIFY;
use windows_sys::Win32::UI::Shell::NOTIFYICONDATAW;
use windows_sys::Win32::UI::Shell::Shell_NotifyIconW;
use windows_sys::Win32::UI::WindowsAndMessaging::AppendMenuW;
use windows_sys::Win32::UI::WindowsAndMessaging::CREATESTRUCTW;
use windows_sys::Win32::UI::WindowsAndMessaging::CreatePopupMenu;
use windows_sys::Win32::UI::WindowsAndMessaging::CreateWindowExW;
use windows_sys::Win32::UI::WindowsAndMessaging::DefWindowProcW;
use windows_sys::Win32::UI::WindowsAndMessaging::DestroyMenu;
use windows_sys::Win32::UI::WindowsAndMessaging::DestroyWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::DispatchMessageW;
use windows_sys::Win32::UI::WindowsAndMessaging::EnableMenuItem;
use windows_sys::Win32::UI::WindowsAndMessaging::GWLP_USERDATA;
use windows_sys::Win32::UI::WindowsAndMessaging::GetCursorPos;
use windows_sys::Win32::UI::WindowsAndMessaging::GetMessageW;
use windows_sys::Win32::UI::WindowsAndMessaging::GetWindowLongPtrW;
use windows_sys::Win32::UI::WindowsAndMessaging::HICON;
use windows_sys::Win32::UI::WindowsAndMessaging::KillTimer;
use windows_sys::Win32::UI::WindowsAndMessaging::MF_BYCOMMAND;
use windows_sys::Win32::UI::WindowsAndMessaging::MF_CHECKED;
use windows_sys::Win32::UI::WindowsAndMessaging::MF_GRAYED;
use windows_sys::Win32::UI::WindowsAndMessaging::MF_SEPARATOR;
use windows_sys::Win32::UI::WindowsAndMessaging::MF_STRING;
use windows_sys::Win32::UI::WindowsAndMessaging::MF_UNCHECKED;
use windows_sys::Win32::UI::WindowsAndMessaging::MSG;
use windows_sys::Win32::UI::WindowsAndMessaging::PostMessageW;
use windows_sys::Win32::UI::WindowsAndMessaging::PostQuitMessage;
use windows_sys::Win32::UI::WindowsAndMessaging::RegisterClassExW;
use windows_sys::Win32::UI::WindowsAndMessaging::RegisterWindowMessageW;
use windows_sys::Win32::UI::WindowsAndMessaging::SetForegroundWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::SetTimer;
use windows_sys::Win32::UI::WindowsAndMessaging::SetWindowLongPtrW;
use windows_sys::Win32::UI::WindowsAndMessaging::TPM_LEFTALIGN;
use windows_sys::Win32::UI::WindowsAndMessaging::TPM_RETURNCMD;
use windows_sys::Win32::UI::WindowsAndMessaging::TPM_RIGHTBUTTON;
use windows_sys::Win32::UI::WindowsAndMessaging::TPM_TOPALIGN;
use windows_sys::Win32::UI::WindowsAndMessaging::TrackPopupMenu;
use windows_sys::Win32::UI::WindowsAndMessaging::TranslateMessage;
use windows_sys::Win32::UI::WindowsAndMessaging::WM_CLOSE;
use windows_sys::Win32::UI::WindowsAndMessaging::WM_CONTEXTMENU;
use windows_sys::Win32::UI::WindowsAndMessaging::WM_DESTROY;
use windows_sys::Win32::UI::WindowsAndMessaging::WM_LBUTTONDBLCLK;
use windows_sys::Win32::UI::WindowsAndMessaging::WM_NCCREATE;
use windows_sys::Win32::UI::WindowsAndMessaging::WM_NCDESTROY;
use windows_sys::Win32::UI::WindowsAndMessaging::WM_RBUTTONUP;
use windows_sys::Win32::UI::WindowsAndMessaging::WM_TIMER;
use windows_sys::Win32::UI::WindowsAndMessaging::WM_USER;
use windows_sys::Win32::UI::WindowsAndMessaging::WNDCLASSEXW;
use windows_sys::Win32::UI::WindowsAndMessaging::WS_OVERLAPPEDWINDOW;

const TRAY_WINDOW_CLASS: &str = "TeamyBrokerTrayWindow";
const TRAY_ICON_ID: u32 = 1;
const WM_TRAY_CALLBACK: u32 = WM_USER + 1;
const TIMER_REFRESH_COUNTS: usize = 1;
const TOOLTIP_REFRESH_MILLIS: u32 = 2_000;

const CMD_SHOW_LOGS: usize = 0x4001;
const CMD_HIDE_LOGS: usize = 0x4002;
const CMD_TOGGLE_AUTOSTART: usize = 0x4003;
const CMD_OPEN_CONFIG: usize = 0x4004;
const CMD_PURGE_ALL: usize = 0x4005;
const CMD_REVOKE_GRANTS: usize = 0x4006;
const CMD_STOP_BROKER: usize = 0x4007;

/// Running Windows system tray controller for the resident broker daemon.
///
/// Dropping this guard posts `WM_CLOSE`, removes the notification icon, and joins the tray thread.
#[derive(Debug)]
pub(crate) struct TrayGuard {
    hwnd_bits: isize,
    thread: Option<JoinHandle<()>>,
}

impl TrayGuard {
    /// Start the resident broker system tray on a dedicated Win32 message-loop thread.
    pub(crate) fn start(
        engine: Arc<Engine>,
        runtime: Handle,
        inherited_console: bool,
    ) -> eyre::Result<Self> {
        let (ready_tx, ready_rx) = sync_channel(1);
        let thread = thread::Builder::new()
            .name("teamy-broker-tray".into())
            .spawn(move || {
                let config = TrayConfig {
                    engine,
                    runtime,
                    inherited_console,
                    log_buffer: LOG_BUFFER.clone(),
                };
                if let Err(error) = run_tray_thread(config, &ready_tx) {
                    let _ = ready_tx.send(Err(error.to_string()));
                }
            })?;
        match ready_rx.recv() {
            Ok(Ok(hwnd_bits)) => Ok(Self {
                hwnd_bits,
                thread: Some(thread),
            }),
            Ok(Err(message)) => {
                let _ = thread.join();
                eyre::bail!("tray startup failed: {message}");
            }
            Err(_closed) => {
                let _ = thread.join();
                eyre::bail!("tray thread exited before reporting readiness");
            }
        }
    }
}

impl Drop for TrayGuard {
    fn drop(&mut self) {
        if self.hwnd_bits != 0 {
            let hwnd = self.hwnd_bits as *mut c_void;
            // SAFETY: posts `WM_CLOSE` to our owned tray HWND for clean teardown.
            let _ = unsafe { PostMessageW(hwnd, WM_CLOSE, 0, 0) };
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

struct TrayConfig {
    engine: Arc<Engine>,
    runtime: Handle,
    inherited_console: bool,
    log_buffer: LogBuffer,
}

struct TrayState {
    engine: Arc<Engine>,
    runtime: Handle,
    inherited_console: bool,
    console_mode: ConsoleMode,
    log_buffer: LogBuffer,
    taskbar_created_msg: u32,
    redacted_counts: (u64, u64),
}

impl TrayState {
    fn new(config: TrayConfig, taskbar_created_msg: u32) -> Self {
        let console_mode = if config.inherited_console {
            ConsoleMode::Inherited
        } else {
            ConsoleMode::Detached
        };
        let redacted_counts = config.engine.try_redacted_counts().unwrap_or((0, 0));
        Self {
            engine: config.engine,
            runtime: config.runtime,
            inherited_console: config.inherited_console,
            console_mode,
            log_buffer: config.log_buffer,
            taskbar_created_msg,
            redacted_counts,
        }
    }

    fn refresh_counts(&mut self, hwnd: HWND, force_update: bool) {
        let previous = self.redacted_counts;
        if let Some(counts) = self.engine.try_redacted_counts() {
            self.redacted_counts = counts;
        }
        if force_update || self.redacted_counts != previous {
            update_tray_tooltip(hwnd, self.redacted_counts.0, self.redacted_counts.1);
        }
    }

    fn show_logs(&mut self) {
        if let Err(error) =
            tray_console::show_owned_console(&self.log_buffer, &mut self.console_mode)
        {
            tracing::warn!(%error, "Failed to open log console");
        }
    }

    fn hide_logs(&mut self) {
        if let Err(error) =
            tray_console::hide_owned_console(self.inherited_console, &mut self.console_mode)
        {
            tracing::warn!(%error, "Failed to hide log console");
        }
    }

    fn toggle_logs(&mut self) {
        if self.console_mode == ConsoleMode::Owned {
            self.hide_logs();
        } else {
            self.show_logs();
        }
    }

    fn toggle_autostart() {
        match autostart::toggle_for_current_exe() {
            Ok(report) => {
                tracing::info!(
                    enabled = report.enabled,
                    "Updated Windows sign-in auto-start"
                );
            }
            Err(error) => {
                tracing::warn!(%error, "Failed to update Windows sign-in auto-start");
            }
        }
    }

    fn open_config_folder() {
        match AppHome::resolve() {
            Ok(home) => {
                let _ = home.ensure_dir();
                if let Err(error) = Command::new("explorer.exe").arg(&home.0).spawn() {
                    tracing::warn!(%error, "Failed to open broker config folder");
                }
            }
            Err(error) => {
                tracing::warn!(%error, "Failed to resolve broker config folder");
            }
        }
    }

    fn purge_all_leases(&self) {
        let engine = Arc::clone(&self.engine);
        self.runtime.spawn(async move {
            match engine.purge(None).await {
                Ok(()) => tracing::info!("Purged all broker leases from system tray"),
                Err(_redacted) => tracing::warn!("Tray lease purge reported incomplete cleanup"),
            }
        });
    }

    fn revoke_all_grants(&self) {
        let engine = Arc::clone(&self.engine);
        self.runtime.spawn(async move {
            match engine.revoke_remembered_grants(None).await {
                Ok(result) => tracing::info!(
                    revoked_count = result.revoked_count,
                    "Revoked all remembered broker grants from system tray"
                ),
                Err(_redacted) => {
                    tracing::warn!("Tray remembered-grant revocation failed");
                }
            }
        });
    }

    fn request_stop(&self, hwnd: HWND) {
        tracing::info!("Stop requested from system tray");
        self.engine.stop_ready.store(true, Ordering::SeqCst);
        // SAFETY: posts `WM_CLOSE` to our owned tray window.
        let _ = unsafe { PostMessageW(hwnd, WM_CLOSE, 0, 0) };
    }
}

fn ensure_tray_window_class() -> bool {
    static REGISTERED: OnceLock<bool> = OnceLock::new();
    *REGISTERED.get_or_init(|| {
        let class_name = identity::wide(TRAY_WINDOW_CLASS);
        // SAFETY: queries this executable's `HINSTANCE`.
        let instance = unsafe { GetModuleHandleW(ptr::null()) };
        let wc = WNDCLASSEXW {
            cbSize: u32::try_from(mem::size_of::<WNDCLASSEXW>()).unwrap_or(0),
            style: 0,
            lpfnWndProc: Some(wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: instance,
            hIcon: app_icon::load_large(),
            hCursor: ptr::null_mut(),
            hbrBackground: ptr::null_mut(),
            lpszMenuName: ptr::null(),
            lpszClassName: class_name.as_ptr(),
            hIconSm: app_icon::load_small(),
        };
        // SAFETY: `wc` and `class_name` stay live for synchronous registration.
        unsafe { RegisterClassExW(&raw const wc) != 0 }
    })
}

fn run_tray_thread(
    config: TrayConfig,
    ready_tx: &SyncSender<Result<isize, String>>,
) -> eyre::Result<()> {
    eyre::ensure!(
        ensure_tray_window_class(),
        "tray window class registration failed"
    );
    let taskbar_msg_name = identity::wide("TaskbarCreated");
    // SAFETY: NUL-terminated UTF-16 message name stays live for synchronous registration.
    let taskbar_created_msg = unsafe { RegisterWindowMessageW(taskbar_msg_name.as_ptr()) };

    let state = Box::new(TrayState::new(config, taskbar_created_msg));
    let initial_counts = state.redacted_counts;
    let state_ptr = Box::into_raw(state);

    let class_name = identity::wide(TRAY_WINDOW_CLASS);
    let title = identity::wide("teamy-broker");
    // SAFETY: queries this executable's `HINSTANCE`.
    let instance = unsafe { GetModuleHandleW(ptr::null()) };
    // SAFETY: all wide strings stay live; `state_ptr` ownership transfers into `GWLP_USERDATA` on `WM_NCCREATE`.
    let hwnd = unsafe {
        CreateWindowExW(
            0,
            class_name.as_ptr(),
            title.as_ptr(),
            WS_OVERLAPPEDWINDOW,
            0,
            0,
            0,
            0,
            ptr::null_mut(),
            ptr::null_mut(),
            instance,
            state_ptr.cast(),
        )
    };
    if hwnd.is_null() {
        // SAFETY: window creation failed before `WM_NCDESTROY`, so reclaim the boxed state here.
        let _reclaimed = unsafe { Box::from_raw(state_ptr) };
        eyre::bail!("tray window creation failed");
    }

    if let Err(error) = add_tray_icon(hwnd, initial_counts.0, initial_counts.1) {
        // SAFETY: tears down our owned tray window when icon registration fails.
        unsafe { DestroyWindow(hwnd) };
        return Err(error);
    }
    // SAFETY: schedules periodic non-blocking count refreshes on our owned tray window.
    let _ = unsafe { SetTimer(hwnd, TIMER_REFRESH_COUNTS, TOOLTIP_REFRESH_MILLIS, None) };

    tracing::info!("System tray icon initialized");
    let _ = ready_tx.send(Ok(hwnd as isize));

    let mut msg = MSG::default();
    loop {
        // SAFETY: pumps Win32 messages for this dedicated tray thread.
        let status = unsafe { GetMessageW(&raw mut msg, ptr::null_mut(), 0, 0) };
        if status <= 0 {
            break;
        }
        // SAFETY: translates virtual-key messages for our tray loop.
        unsafe { TranslateMessage(&raw const msg) };
        // SAFETY: dispatches queued message to our tray window proc.
        unsafe { DispatchMessageW(&raw const msg) };
    }
    Ok(())
}

fn load_tray_icon() -> HICON {
    app_icon::load_small()
}

fn format_tray_tooltip(active_leases: u64, active_remembered_grants: u64) -> String {
    format!(
        "teamy-broker — {active_leases} active lease{}, {active_remembered_grants} remembered grant{}",
        if active_leases == 1 { "" } else { "s" },
        if active_remembered_grants == 1 {
            ""
        } else {
            "s"
        },
    )
}

fn format_tray_status_label(active_leases: u64, active_remembered_grants: u64) -> String {
    format!(
        "Active: {active_leases} lease{} · {active_remembered_grants} remembered grant{}",
        if active_leases == 1 { "" } else { "s" },
        if active_remembered_grants == 1 {
            ""
        } else {
            "s"
        },
    )
}

fn copy_tip(target: &mut [u16; 128], text: &str) {
    let tip = identity::wide(text);
    let max_chars = target.len() - 1;
    let len = tip.len().saturating_sub(1).min(max_chars);
    target.fill(0);
    target[..len].copy_from_slice(&tip[..len]);
}

fn build_notify_icon_data(
    hwnd: HWND,
    icon: HICON,
    active_leases: u64,
    active_remembered_grants: u64,
) -> NOTIFYICONDATAW {
    // SAFETY: `NOTIFYICONDATAW` is a plain Win32 C struct where all-zeros is a valid base value.
    let mut data: NOTIFYICONDATAW = unsafe { mem::zeroed() };
    data.cbSize = u32::try_from(mem::size_of::<NOTIFYICONDATAW>()).unwrap_or(0);
    data.hWnd = hwnd;
    data.uID = TRAY_ICON_ID;
    data.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
    data.uCallbackMessage = WM_TRAY_CALLBACK;
    data.hIcon = icon;
    copy_tip(
        &mut data.szTip,
        &format_tray_tooltip(active_leases, active_remembered_grants),
    );
    data
}

fn add_tray_icon(
    hwnd: HWND,
    active_leases: u64,
    active_remembered_grants: u64,
) -> eyre::Result<()> {
    let icon = load_tray_icon();
    let data = build_notify_icon_data(hwnd, icon, active_leases, active_remembered_grants);
    // SAFETY: initialized `NOTIFYICONDATAW` stays live for synchronous shell registration.
    let added = unsafe { Shell_NotifyIconW(NIM_ADD, &raw const data) };
    eyre::ensure!(added != 0, "failed to add tray icon");
    Ok(())
}

fn update_tray_tooltip(hwnd: HWND, active_leases: u64, active_remembered_grants: u64) {
    // SAFETY: `NOTIFYICONDATAW` is a plain Win32 C struct where all-zeros is a valid base value.
    let mut data: NOTIFYICONDATAW = unsafe { mem::zeroed() };
    data.cbSize = u32::try_from(mem::size_of::<NOTIFYICONDATAW>()).unwrap_or(0);
    data.hWnd = hwnd;
    data.uID = TRAY_ICON_ID;
    data.uFlags = NIF_TIP;
    copy_tip(
        &mut data.szTip,
        &format_tray_tooltip(active_leases, active_remembered_grants),
    );
    // SAFETY: updates only the tooltip string for our owned notification icon.
    let _ = unsafe { Shell_NotifyIconW(NIM_MODIFY, &raw const data) };
}

fn delete_tray_icon(hwnd: HWND) {
    // SAFETY: `NOTIFYICONDATAW` is a plain Win32 C struct where all-zeros is a valid base value.
    let mut data: NOTIFYICONDATAW = unsafe { mem::zeroed() };
    data.cbSize = u32::try_from(mem::size_of::<NOTIFYICONDATAW>()).unwrap_or(0);
    data.hWnd = hwnd;
    data.uID = TRAY_ICON_ID;
    // SAFETY: removes only our owned tray icon on shutdown.
    let _ = unsafe { Shell_NotifyIconW(NIM_DELETE, &raw const data) };
}

fn append_menu_item(menu: *mut c_void, flags: u32, id: usize, label: &str) {
    let wide = identity::wide(label);
    // SAFETY: NUL-terminated UTF-16 menu label stays live for synchronous `AppendMenuW`.
    let _ = unsafe { AppendMenuW(menu, flags, id, wide.as_ptr()) };
}

fn show_context_menu(hwnd: HWND, state: &mut TrayState) {
    // SAFETY: brings hidden tray owner to foreground so menu dismisses cleanly when clicking away.
    let _ = unsafe { SetForegroundWindow(hwnd) };
    // SAFETY: creates a temporary popup menu destroyed below.
    let menu = unsafe { CreatePopupMenu() };
    if menu.is_null() {
        return;
    }

    state.refresh_counts(hwnd, false);
    let autostart_checked = autostart::status_for_current_exe()
        .is_ok_and(|report| report.enabled && report.matches_current_executable);
    let autostart_flags = MF_STRING
        | if autostart_checked {
            MF_CHECKED
        } else {
            MF_UNCHECKED
        };

    let status_label = format_tray_status_label(state.redacted_counts.0, state.redacted_counts.1);
    append_menu_item(menu, MF_STRING | MF_GRAYED, 0, &status_label);
    // SAFETY: appends separator to our owned popup menu.
    let _ = unsafe { AppendMenuW(menu, MF_SEPARATOR, 0, ptr::null()) };
    append_menu_item(menu, MF_STRING, CMD_SHOW_LOGS, "Show logs");
    append_menu_item(menu, MF_STRING, CMD_HIDE_LOGS, "Hide logs");
    // SAFETY: appends separator to our owned popup menu.
    let _ = unsafe { AppendMenuW(menu, MF_SEPARATOR, 0, ptr::null()) };
    append_menu_item(
        menu,
        autostart_flags,
        CMD_TOGGLE_AUTOSTART,
        "Start at Windows sign-in",
    );
    append_menu_item(menu, MF_STRING, CMD_OPEN_CONFIG, "Open config folder");
    // SAFETY: appends separator to our owned popup menu.
    let _ = unsafe { AppendMenuW(menu, MF_SEPARATOR, 0, ptr::null()) };
    append_menu_item(menu, MF_STRING, CMD_PURGE_ALL, "Purge all leases");
    append_menu_item(
        menu,
        MF_STRING,
        CMD_REVOKE_GRANTS,
        "Revoke all remembered grants",
    );
    append_menu_item(menu, MF_STRING, CMD_STOP_BROKER, "Stop broker");

    if state.console_mode == ConsoleMode::Owned {
        let id = u32::try_from(CMD_SHOW_LOGS).unwrap_or(0);
        // SAFETY: disables "Show logs" while the log console is already visible.
        let _ = unsafe { EnableMenuItem(menu, id, MF_BYCOMMAND | MF_GRAYED) };
    } else {
        let id = u32::try_from(CMD_HIDE_LOGS).unwrap_or(0);
        // SAFETY: disables "Hide logs" while no owned log console is visible.
        let _ = unsafe { EnableMenuItem(menu, id, MF_BYCOMMAND | MF_GRAYED) };
    }

    let mut cursor = POINT { x: 0, y: 0 };
    // SAFETY: reads cursor coordinates to anchor the context menu.
    let _ = unsafe { GetCursorPos(&raw mut cursor) };
    // SAFETY: displays modal popup menu owned by our tray window and returns selected command ID.
    let selection = unsafe {
        TrackPopupMenu(
            menu,
            TPM_RIGHTBUTTON | TPM_TOPALIGN | TPM_LEFTALIGN | TPM_RETURNCMD,
            cursor.x,
            cursor.y,
            0,
            hwnd,
            ptr::null(),
        )
    };
    // SAFETY: frees the popup menu handle created above.
    let _ = unsafe { DestroyMenu(menu) };

    match usize::try_from(selection).unwrap_or(0) {
        CMD_SHOW_LOGS => state.show_logs(),
        CMD_HIDE_LOGS => state.hide_logs(),
        CMD_TOGGLE_AUTOSTART => TrayState::toggle_autostart(),
        CMD_OPEN_CONFIG => TrayState::open_config_folder(),
        CMD_PURGE_ALL => state.purge_all_leases(),
        CMD_REVOKE_GRANTS => state.revoke_all_grants(),
        CMD_STOP_BROKER => state.request_stop(hwnd),
        _ => {}
    }
}

fn state_ptr_from_hwnd(hwnd: HWND) -> Option<*mut TrayState> {
    // SAFETY: reads our `GWLP_USERDATA` state pointer from our owned tray window.
    let raw = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) };
    if raw == 0 {
        None
    } else {
        Some(raw as *mut TrayState)
    }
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
            // SAFETY: stores our owned `TrayState` pointer in `GWLP_USERDATA`.
            unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, create.lpCreateParams as isize) };
        }
        // SAFETY: forwards standard non-client creation to Win32.
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }
    if msg == WM_NCDESTROY {
        // SAFETY: clears `GWLP_USERDATA` and reclaims our boxed `TrayState` once on final teardown.
        let raw = unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0) };
        if raw != 0 {
            // SAFETY: `raw` was produced by `Box::into_raw` in `run_tray_thread` and is reclaimed once here.
            let _reclaimed = unsafe { Box::from_raw(raw as *mut TrayState) };
        }
        // SAFETY: forwards standard non-client destruction to Win32.
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }

    let Some(state_ptr) = state_ptr_from_hwnd(hwnd) else {
        // SAFETY: forwards early/late messages with no bound state to Win32.
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    };
    // SAFETY: single-threaded Win32 window procedure; `state_ptr` stays valid until `WM_NCDESTROY`.
    let state = unsafe { &mut *state_ptr };

    match msg {
        WM_TRAY_CALLBACK => {
            let event = u32::try_from(lparam.cast_unsigned() & 0xFFFF_FFFF).unwrap_or(0);
            if event == WM_RBUTTONUP || event == WM_CONTEXTMENU {
                show_context_menu(hwnd, state);
            } else if event == WM_LBUTTONDBLCLK {
                state.toggle_logs();
            }
            0
        }
        WM_TIMER if wparam == TIMER_REFRESH_COUNTS => {
            state.refresh_counts(hwnd, false);
            0
        }
        WM_CLOSE => {
            // SAFETY: destroys only our owned tray window.
            unsafe { DestroyWindow(hwnd) };
            0
        }
        WM_DESTROY => {
            // SAFETY: cancels our owned count-refresh timer before tearing down the tray icon.
            let _ = unsafe { KillTimer(hwnd, TIMER_REFRESH_COUNTS) };
            if state.console_mode == ConsoleMode::Owned {
                state.hide_logs();
            }
            delete_tray_icon(hwnd);
            // SAFETY: terminates this dedicated tray thread's message loop.
            unsafe { PostQuitMessage(0) };
            0
        }
        other if state.taskbar_created_msg != 0 && other == state.taskbar_created_msg => {
            state.refresh_counts(hwnd, false);
            if let Err(error) =
                add_tray_icon(hwnd, state.redacted_counts.0, state.redacted_counts.1)
            {
                tracing::warn!(%error, "Failed to restore tray icon after Explorer restart");
            }
            0
        }
        _ => {
            // SAFETY: forwards unhandled messages to Win32 default window procedure.
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tooltip_and_status_label_format_numeric_counts_within_shell_limit() {
        assert_eq!(
            format_tray_tooltip(0, 0),
            "teamy-broker — 0 active leases, 0 remembered grants"
        );
        assert_eq!(
            format_tray_tooltip(1, 1),
            "teamy-broker — 1 active lease, 1 remembered grant"
        );
        assert_eq!(
            format_tray_status_label(2, 1),
            "Active: 2 leases · 1 remembered grant"
        );
        assert_eq!(
            format_tray_status_label(1, 3),
            "Active: 1 lease · 3 remembered grants"
        );

        let max_tip = format_tray_tooltip(u64::MAX, u64::MAX);
        let mut buf = [0_u16; 128];
        copy_tip(&mut buf, &max_tip);
        let nul = buf.iter().position(|c| *c == 0).unwrap();
        assert!(nul <= 127);
        assert_eq!(String::from_utf16(&buf[..nul]).unwrap(), max_tip);
    }
}
