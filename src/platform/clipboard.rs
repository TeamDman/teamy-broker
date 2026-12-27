use std::ptr;
use std::thread;
use std::time::Duration;
use windows_sys::Win32::Foundation::GlobalFree;
use windows_sys::Win32::Foundation::HGLOBAL;
use windows_sys::Win32::System::DataExchange::CloseClipboard;
use windows_sys::Win32::System::DataExchange::EmptyClipboard;
use windows_sys::Win32::System::DataExchange::OpenClipboard;
use windows_sys::Win32::System::DataExchange::SetClipboardData;
use windows_sys::Win32::System::Memory::GMEM_MOVEABLE;
use windows_sys::Win32::System::Memory::GlobalAlloc;
use windows_sys::Win32::System::Memory::GlobalLock;
use windows_sys::Win32::System::Memory::GlobalUnlock;
use windows_sys::Win32::System::Ole::CF_UNICODETEXT;

struct OwnedGlobalMem(HGLOBAL);

impl OwnedGlobalMem {
    fn disarm(&mut self) {
        self.0 = ptr::null_mut();
    }
}

impl Drop for OwnedGlobalMem {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: this handle was allocated via `GlobalAlloc` and was never transferred to Windows.
            let _ = unsafe { GlobalFree(self.0) };
        }
    }
}

struct OpenClipboardGuard;

impl Drop for OpenClipboardGuard {
    fn drop(&mut self) {
        // SAFETY: closes the clipboard opened for the current thread by `OpenClipboard`.
        let _ = unsafe { CloseClipboard() };
    }
}

/// Copy UTF-8 text to the Windows clipboard using native Win32 APIs (zero subprocesses).
///
/// # Errors
/// Returns an error if memory allocation fails, the clipboard remains locked, or `SetClipboardData` fails.
pub fn copy_text(text: &str) -> eyre::Result<()> {
    let wide: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
    let byte_len = wide
        .len()
        .checked_mul(size_of::<u16>())
        .ok_or_else(|| eyre::eyre!("clipboard payload too large"))?;

    // SAFETY: allocates a movable global memory block sized for the NUL-terminated UTF-16 string.
    let handle = unsafe { GlobalAlloc(GMEM_MOVEABLE, byte_len) };
    eyre::ensure!(!handle.is_null(), "clipboard memory allocation failed");
    let mut owned = OwnedGlobalMem(handle);

    // SAFETY: `owned.0` is a live movable global memory handle allocated above.
    let locked = unsafe { GlobalLock(owned.0) };
    eyre::ensure!(!locked.is_null(), "clipboard memory lock failed");
    // SAFETY: `locked` points to `byte_len` writable bytes matching `wide.len()` UTF-16 code units.
    unsafe { ptr::copy_nonoverlapping(wide.as_ptr(), locked.cast::<u16>(), wide.len()) };
    // SAFETY: balances the successful `GlobalLock` call above.
    let _ = unsafe { GlobalUnlock(owned.0) };

    let mut opened = false;
    for attempt in 0..5 {
        // SAFETY: opens the session clipboard associated with the current task (NULL owner).
        if unsafe { OpenClipboard(ptr::null_mut()) } != 0 {
            opened = true;
            break;
        }
        if attempt < 4 {
            thread::sleep(Duration::from_millis(10));
        }
    }
    eyre::ensure!(opened, "clipboard is busy or unavailable");
    let _clipboard = OpenClipboardGuard;

    // SAFETY: clipboard is open for the current thread; emptying takes ownership for `SetClipboardData`.
    let emptied = unsafe { EmptyClipboard() };
    eyre::ensure!(emptied != 0, "failed to clear clipboard");

    // SAFETY: clipboard is open and `owned.0` is an unlocked `GMEM_MOVEABLE` UTF-16 buffer.
    let placed = unsafe { SetClipboardData(u32::from(CF_UNICODETEXT), owned.0) };
    eyre::ensure!(!placed.is_null(), "failed to set clipboard text");
    // Windows owns the global memory block after `SetClipboardData` succeeds.
    owned.disarm();
    Ok(())
}
