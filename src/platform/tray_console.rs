use super::identity;
use crate::log_buffer::LogBuffer;
use std::io;
use std::io::Write;
use std::ptr;
use windows::Win32::Foundation::HANDLE as OwnedHandle;
use windows::core::Owned;
use windows_sys::Win32::Foundation::GENERIC_READ;
use windows_sys::Win32::Foundation::GENERIC_WRITE;
use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
use windows_sys::Win32::Storage::FileSystem::CreateFileW;
use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_NORMAL;
use windows_sys::Win32::Storage::FileSystem::FILE_SHARE_READ;
use windows_sys::Win32::Storage::FileSystem::FILE_SHARE_WRITE;
use windows_sys::Win32::Storage::FileSystem::OPEN_EXISTING;
use windows_sys::Win32::System::Console::ATTACH_PARENT_PROCESS;
use windows_sys::Win32::System::Console::AllocConsole;
use windows_sys::Win32::System::Console::AttachConsole;
use windows_sys::Win32::System::Console::ENABLE_VIRTUAL_TERMINAL_PROCESSING;
use windows_sys::Win32::System::Console::FreeConsole;
use windows_sys::Win32::System::Console::GetConsoleMode;
use windows_sys::Win32::System::Console::GetConsoleProcessList;
use windows_sys::Win32::System::Console::GetConsoleWindow;
use windows_sys::Win32::System::Console::GetStdHandle;
use windows_sys::Win32::System::Console::STD_ERROR_HANDLE;
use windows_sys::Win32::System::Console::STD_INPUT_HANDLE;
use windows_sys::Win32::System::Console::STD_OUTPUT_HANDLE;
use windows_sys::Win32::System::Console::SetConsoleMode;
use windows_sys::Win32::System::Console::SetConsoleTitleW;
use windows_sys::Win32::System::Console::SetStdHandle;
use windows_sys::Win32::UI::WindowsAndMessaging::EnableMenuItem;
use windows_sys::Win32::UI::WindowsAndMessaging::GetSystemMenu;
use windows_sys::Win32::UI::WindowsAndMessaging::MF_BYCOMMAND;
use windows_sys::Win32::UI::WindowsAndMessaging::MF_GRAYED;
use windows_sys::Win32::UI::WindowsAndMessaging::SC_CLOSE;
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOW;
use windows_sys::Win32::UI::WindowsAndMessaging::ShowWindow;

/// Current console attachment state for the tray log viewer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ConsoleMode {
    Detached,
    Inherited,
    Owned,
}

fn console_process_count() -> u32 {
    let mut pids = [0_u32; 4];
    // SAFETY: `pids` is a live writable buffer for `GetConsoleProcessList`.
    unsafe { GetConsoleProcessList(pids.as_mut_ptr(), 4) }
}

/// Returns true when the current process shares its console with a parent process (e.g., terminal).
#[must_use]
pub(crate) fn is_inheriting_console() -> bool {
    console_process_count() > 1
}

/// Detach any uninherited default console (including windowless `CREATE_NO_WINDOW` consoles).
pub(crate) fn detach_default_console_if_uninherited() {
    if console_process_count() != 1 {
        return;
    }
    unbind_std_handles();
    // SAFETY: frees only this process's own uninherited console.
    let _ = unsafe { FreeConsole() };
}

/// Allocate a dedicated log console, rebind std streams, and replay buffered diagnostic logs.
pub(crate) fn show_owned_console(
    log_buffer: &LogBuffer,
    mode: &mut ConsoleMode,
) -> eyre::Result<()> {
    if *mode == ConsoleMode::Owned {
        focus_console_window();
        return Ok(());
    }
    if *mode == ConsoleMode::Inherited || console_process_count() > 0 {
        unbind_std_handles();
        // SAFETY: detaches any existing console before allocating a dedicated log console.
        let freed = unsafe { FreeConsole() } != 0;
        eyre::ensure!(freed, "console detach failed");
    }
    // SAFETY: allocates a dedicated Win32 console for live log inspection.
    let allocated = unsafe { AllocConsole() } != 0;
    eyre::ensure!(allocated, "console allocation failed");
    rebind_std_handles_to_console()?;
    configure_owned_console_window();
    let mut stdout = io::stdout();
    log_buffer.replay(&mut stdout)?;
    let _ = writeln!(
        stdout,
        "Tip: Use the teamy-broker tray icon -> Hide logs (or double-click the icon) to hide this window without stopping the broker."
    );
    let _ = stdout.flush();
    *mode = ConsoleMode::Owned;
    tracing::info!("Log console opened");
    Ok(())
}

/// Close the dedicated log console and optionally reattach to an inherited parent terminal.
pub(crate) fn hide_owned_console(
    inherited_available: bool,
    mode: &mut ConsoleMode,
) -> eyre::Result<()> {
    if *mode != ConsoleMode::Owned {
        return Ok(());
    }
    tracing::info!("Log console hidden");
    unbind_std_handles();
    // SAFETY: closes only this process's dedicated log console.
    let freed = unsafe { FreeConsole() } != 0;
    eyre::ensure!(freed, "console detach failed");
    if inherited_available {
        // SAFETY: reattaches to parent process console when originally launched foreground.
        if unsafe { AttachConsole(ATTACH_PARENT_PROCESS) } != 0
            && rebind_std_handles_to_console().is_ok()
        {
            *mode = ConsoleMode::Inherited;
            return Ok(());
        }
    }
    *mode = ConsoleMode::Detached;
    Ok(())
}

fn focus_console_window() {
    // SAFETY: retrieves this process's current console window handle, if any.
    let console = unsafe { GetConsoleWindow() };
    if !console.is_null() {
        // SAFETY: shows our owned console window.
        unsafe { ShowWindow(console, SW_SHOW) };
    }
}

fn configure_owned_console_window() {
    let title = identity::wide("teamy-broker logs");
    // SAFETY: NUL-terminated UTF-16 title string stays live for the call.
    let _ = unsafe { SetConsoleTitleW(title.as_ptr()) };
    // SAFETY: reads this process's current stdout handle.
    let stdout = unsafe { GetStdHandle(STD_OUTPUT_HANDLE) };
    if is_valid_handle(stdout) {
        let mut console_mode = 0_u32;
        // SAFETY: queries console output mode on a valid console handle.
        if unsafe { GetConsoleMode(stdout, &raw mut console_mode) } != 0 {
            // SAFETY: enables ANSI escape rendering on the newly allocated console.
            let _ = unsafe {
                SetConsoleMode(stdout, console_mode | ENABLE_VIRTUAL_TERMINAL_PROCESSING)
            };
        }
    }
    // SAFETY: retrieves the owned console window handle.
    let console = unsafe { GetConsoleWindow() };
    if !console.is_null() {
        // SAFETY: obtains the system menu of our owned console window.
        let sys_menu = unsafe { GetSystemMenu(console, 0) };
        if !sys_menu.is_null() {
            // SAFETY: disables the conhost close button so closing it cannot kill the daemon.
            let _ = unsafe { EnableMenuItem(sys_menu, SC_CLOSE, MF_BYCOMMAND | MF_GRAYED) };
        }
        // SAFETY: ensures the newly allocated log console is visible.
        unsafe { ShowWindow(console, SW_SHOW) };
    }
}

fn rebind_std_handles_to_console() -> eyre::Result<()> {
    // SAFETY: reads current stdout handle before replacement.
    let prev_out = unsafe { GetStdHandle(STD_OUTPUT_HANDLE) };
    // SAFETY: reads current stderr handle before replacement.
    let prev_err = unsafe { GetStdHandle(STD_ERROR_HANDLE) };
    // SAFETY: reads current stdin handle before replacement.
    let prev_in = unsafe { GetStdHandle(STD_INPUT_HANDLE) };

    let conout = open_console_device("CONOUT$")?;
    // SAFETY: installs live `CONOUT$` handle as stdout.
    if unsafe { SetStdHandle(STD_OUTPUT_HANDLE, conout) } == 0 {
        close_if_valid(conout);
        eyre::bail!("failed to bind stdout");
    }
    // SAFETY: installs live `CONOUT$` handle as stderr.
    let stderr_bound = unsafe { SetStdHandle(STD_ERROR_HANDLE, conout) } != 0;
    eyre::ensure!(stderr_bound, "failed to bind stderr");
    close_if_distinct(prev_out, conout);
    if prev_err != prev_out {
        close_if_distinct(prev_err, conout);
    }

    if let Ok(conin) = open_console_device("CONIN$") {
        // SAFETY: installs live `CONIN$` handle as stdin.
        if unsafe { SetStdHandle(STD_INPUT_HANDLE, conin) } != 0 {
            close_if_distinct(prev_in, conin);
        } else {
            close_if_valid(conin);
        }
    }
    Ok(())
}

fn unbind_std_handles() {
    // SAFETY: reads current stdout handle before clearing.
    let out = unsafe { GetStdHandle(STD_OUTPUT_HANDLE) };
    // SAFETY: reads current stderr handle before clearing.
    let err = unsafe { GetStdHandle(STD_ERROR_HANDLE) };
    // SAFETY: reads current stdin handle before clearing.
    let inp = unsafe { GetStdHandle(STD_INPUT_HANDLE) };

    // SAFETY: clears stdout standard handle before detaching console.
    let _ = unsafe { SetStdHandle(STD_OUTPUT_HANDLE, ptr::null_mut()) };
    // SAFETY: clears stderr standard handle before detaching console.
    let _ = unsafe { SetStdHandle(STD_ERROR_HANDLE, ptr::null_mut()) };
    // SAFETY: clears stdin standard handle before detaching console.
    let _ = unsafe { SetStdHandle(STD_INPUT_HANDLE, ptr::null_mut()) };

    close_if_valid(out);
    if err != out {
        close_if_valid(err);
    }
    if inp != out && inp != err {
        close_if_valid(inp);
    }
}

fn open_console_device(name: &str) -> eyre::Result<HANDLE> {
    let wide = identity::wide(name);
    // SAFETY: NUL-terminated Win32 console device path stays live for synchronous `CreateFileW`.
    let handle = unsafe {
        CreateFileW(
            wide.as_ptr(),
            GENERIC_READ | GENERIC_WRITE,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            ptr::null(),
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            ptr::null_mut(),
        )
    };
    eyre::ensure!(is_valid_handle(handle), "failed to open console device");
    Ok(handle)
}

fn is_valid_handle(handle: HANDLE) -> bool {
    !handle.is_null() && handle != INVALID_HANDLE_VALUE
}

fn close_if_valid(handle: HANDLE) {
    if is_valid_handle(handle) {
        // SAFETY: transfers ownership of a valid detached standard handle to `Owned` for immediate close.
        let _closed = unsafe { Owned::new(OwnedHandle(handle)) };
    }
}

fn close_if_distinct(handle: HANDLE, replacement: HANDLE) {
    if handle != replacement {
        close_if_valid(handle);
    }
}
