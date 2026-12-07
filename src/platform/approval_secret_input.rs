use crate::protocol::MAX_SECRET;
use std::ptr;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::Gdi::HFONT;
use windows_sys::Win32::UI::WindowsAndMessaging::CreateWindowExW;
use windows_sys::Win32::UI::WindowsAndMessaging::GetWindowTextW;
use windows_sys::Win32::UI::WindowsAndMessaging::MoveWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::SendMessageW;
use windows_sys::Win32::UI::WindowsAndMessaging::SetWindowDisplayAffinity;
use windows_sys::Win32::UI::WindowsAndMessaging::SetWindowTextW;
use windows_sys::Win32::UI::WindowsAndMessaging::WM_SETFONT;
use windows_sys::Win32::UI::WindowsAndMessaging::WS_CHILD;
use windows_sys::Win32::UI::WindowsAndMessaging::WS_TABSTOP;
use windows_sys::Win32::UI::WindowsAndMessaging::WS_VISIBLE;
use zeroize::Zeroizing;

pub(crate) const SECRET_INPUT_CONTROL_ID: usize = 103;
const ES_PASSWORD: u32 = 0x0020;
const ES_AUTOHSCROLL: u32 = 0x0080;
const EM_SETLIMITTEXT: u32 = 0x00C5;
const EM_SETMARGINS: u32 = 0x00D3;
const EC_LEFTMARGIN: usize = 0x0001;
const EC_RIGHTMARGIN: usize = 0x0002;
const WDA_EXCLUDEFROMCAPTURE: u32 = 0x0011;

pub(crate) fn create_at(parent: HWND, area: RECT, font: HFONT) -> Option<usize> {
    // SAFETY: live process-owned approval window; capture exclusion protects manual user input.
    if unsafe { SetWindowDisplayAffinity(parent, WDA_EXCLUDEFROMCAPTURE) } == 0 {
        return None;
    }
    let class = super::identity::wide("EDIT");
    let empty = super::identity::wide("");
    let width = (area.right - area.left).max(40);
    let height = (area.bottom - area.top).max(20);
    // SAFETY: class/text buffers remain live; child is owned and destroyed by the approval window.
    let input = unsafe {
        CreateWindowExW(
            0,
            class.as_ptr(),
            empty.as_ptr(),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | ES_PASSWORD | ES_AUTOHSCROLL,
            area.left,
            area.top,
            width,
            height,
            parent,
            SECRET_INPUT_CONTROL_ID as _,
            ptr::null_mut(),
            ptr::null(),
        )
    };
    if input.is_null() {
        return None;
    }
    // SAFETY: limits only our owned password edit control, no other application UI.
    unsafe { SendMessageW(input, EM_SETLIMITTEXT, MAX_SECRET, 0) };
    apply_font_and_margins(input, font);
    Some(input as usize)
}

pub(crate) fn reposition(handle: usize, area: RECT, font: HFONT) {
    let input = handle as HWND;
    let width = (area.right - area.left).max(40);
    let height = (area.bottom - area.top).max(20);
    // SAFETY: moves only our owned child password control inside its parent client area.
    unsafe { MoveWindow(input, area.left, area.top, width, height, 1) };
    apply_font_and_margins(input, font);
}

fn apply_font_and_margins(input: HWND, font: HFONT) {
    if !font.is_null() {
        // SAFETY: applies our owned DPI-scaled font to our owned child edit control.
        unsafe { SendMessageW(input, WM_SETFONT, font as usize, 1) };
    }
    let margins = (8_isize << 16) | 8_isize;
    // SAFETY: adds horizontal inner padding inside our owned password edit control.
    unsafe {
        SendMessageW(
            input,
            EM_SETMARGINS,
            EC_LEFTMARGIN | EC_RIGHTMARGIN,
            margins,
        )
    };
}

pub(crate) fn read(handle: usize) -> Option<Zeroizing<Vec<u8>>> {
    let input = handle as HWND;
    let mut chars = Zeroizing::new(vec![0u16; MAX_SECRET + 1]);
    // SAFETY: bounded writable buffer reads only this dialog's user-operated input.
    let count =
        unsafe { GetWindowTextW(input, chars.as_mut_ptr(), i32::try_from(chars.len()).ok()?) };
    clear(handle);
    let count = usize::try_from(count).ok()?;
    if count == 0 {
        return None;
    }
    let value = Zeroizing::new(String::from_utf16(&chars[..count]).ok()?);
    if value.len() > MAX_SECRET {
        return None;
    }
    Some(Zeroizing::new(value.as_bytes().to_vec()))
}

pub(crate) fn clear(handle: usize) {
    let empty = super::identity::wide("");
    // SAFETY: clears only the owned password control while its parent is live.
    unsafe { SetWindowTextW(handle as HWND, empty.as_ptr()) };
}
