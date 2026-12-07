use super::approval_dialog_model::ApprovalDialogMode;
use super::approval_dialog_model::BannerTone;
use super::identity;
use windows_sys::Win32::Graphics::Gdi::CLEARTYPE_QUALITY;
use windows_sys::Win32::Graphics::Gdi::CLIP_DEFAULT_PRECIS;
use windows_sys::Win32::Graphics::Gdi::CreateFontW;
use windows_sys::Win32::Graphics::Gdi::CreatePen;
use windows_sys::Win32::Graphics::Gdi::CreateSolidBrush;
use windows_sys::Win32::Graphics::Gdi::DEFAULT_CHARSET;
use windows_sys::Win32::Graphics::Gdi::DEFAULT_PITCH;
use windows_sys::Win32::Graphics::Gdi::DeleteDC;
use windows_sys::Win32::Graphics::Gdi::DeleteObject;
use windows_sys::Win32::Graphics::Gdi::FF_DONTCARE;
use windows_sys::Win32::Graphics::Gdi::FW_BOLD;
use windows_sys::Win32::Graphics::Gdi::FW_NORMAL;
use windows_sys::Win32::Graphics::Gdi::FW_SEMIBOLD;
use windows_sys::Win32::Graphics::Gdi::HBITMAP;
use windows_sys::Win32::Graphics::Gdi::HBRUSH;
use windows_sys::Win32::Graphics::Gdi::HDC;
use windows_sys::Win32::Graphics::Gdi::HFONT;
use windows_sys::Win32::Graphics::Gdi::HPEN;
use windows_sys::Win32::Graphics::Gdi::OUT_DEFAULT_PRECIS;
use windows_sys::Win32::Graphics::Gdi::PS_SOLID;

/// Encode RGB into Win32 `COLORREF` (`0x00BBGGRR`).
#[must_use]
pub(crate) const fn rgb(r: u8, g: u8, b: u8) -> u32 {
    (r as u32) | ((g as u32) << 8) | ((b as u32) << 16)
}

/// Scale a 96-DPI logical pixel measurement to the window's physical DPI.
#[must_use]
pub(crate) fn scale(logical_px: i32, dpi: u32) -> i32 {
    let clamped = i32::try_from(dpi.clamp(72, 480)).unwrap_or(96);
    if logical_px >= 0 {
        (logical_px * clamped + 48) / 96
    } else {
        (logical_px * clamped - 48) / 96
    }
}

/// Convert a tenth-of-a-point font size (e.g. `145` = `14.5pt`) to negative Win32 character height.
#[must_use]
pub(crate) fn font_height(deci_points: i32, dpi: u32) -> i32 {
    let clamped = i32::try_from(dpi.clamp(72, 480)).unwrap_or(96);
    -((deci_points * clamped + 360) / 720)
}

pub(crate) const COLOR_BG: u32 = rgb(14, 19, 29);
pub(crate) const COLOR_HEADER_BG: u32 = rgb(20, 27, 41);
pub(crate) const COLOR_CARD_BG: u32 = rgb(25, 34, 51);
pub(crate) const COLOR_INSET_BG: u32 = rgb(15, 21, 34);
pub(crate) const COLOR_CARD_BORDER: u32 = rgb(44, 57, 81);
pub(crate) const COLOR_DIVIDER: u32 = rgb(36, 48, 70);
pub(crate) const COLOR_TEXT_PRIMARY: u32 = rgb(241, 245, 249);
pub(crate) const COLOR_TEXT_SECONDARY: u32 = rgb(203, 213, 225);
pub(crate) const COLOR_TEXT_MUTED: u32 = rgb(148, 163, 184);
pub(crate) const COLOR_FOCUS_RING: u32 = rgb(147, 197, 253);

pub(crate) const COLOR_PROGRESS_TRACK: u32 = rgb(30, 41, 59);
pub(crate) const COLOR_WARN_AMBER: u32 = rgb(245, 158, 11);
pub(crate) const COLOR_DANGER_ROSE: u32 = rgb(239, 68, 68);

pub(crate) const COLOR_SUPPLY_NORMAL: u32 = rgb(15, 118, 110);
pub(crate) const COLOR_SUPPLY_HOVER: u32 = rgb(20, 150, 138);
pub(crate) const COLOR_SUPPLY_PRESSED: u32 = rgb(17, 94, 89);

pub(crate) const COLOR_DENY_NORMAL: u32 = rgb(38, 49, 70);
pub(crate) const COLOR_DENY_HOVER: u32 = rgb(54, 68, 94);
pub(crate) const COLOR_DENY_PRESSED: u32 = rgb(30, 40, 58);
pub(crate) const COLOR_DENY_BORDER: u32 = rgb(88, 106, 138);

pub(crate) const COLOR_DISABLED_BG: u32 = rgb(28, 36, 52);
pub(crate) const COLOR_DISABLED_TEXT: u32 = rgb(100, 116, 139);
pub(crate) const COLOR_DISABLED_BORDER: u32 = rgb(44, 54, 74);

/// Mode-dependent accent palette.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ModePalette {
    pub accent: u32,
    pub badge_bg: u32,
    pub badge_text: u32,
    pub primary_normal: u32,
    pub primary_hover: u32,
    pub primary_pressed: u32,
}

#[must_use]
pub(crate) const fn mode_palette(mode: ApprovalDialogMode) -> ModePalette {
    match mode {
        ApprovalDialogMode::Credential => ModePalette {
            accent: rgb(56, 189, 248),
            badge_bg: rgb(18, 44, 68),
            badge_text: rgb(125, 211, 252),
            primary_normal: rgb(37, 99, 235),
            primary_hover: rgb(59, 130, 246),
            primary_pressed: rgb(29, 78, 216),
        },
        ApprovalDialogMode::SyntheticFixture => ModePalette {
            accent: rgb(245, 158, 11),
            badge_bg: rgb(66, 42, 14),
            badge_text: rgb(253, 224, 71),
            primary_normal: rgb(217, 119, 6),
            primary_hover: rgb(245, 158, 11),
            primary_pressed: rgb(180, 83, 9),
        },
        ApprovalDialogMode::PreviewDummy => ModePalette {
            accent: rgb(167, 139, 250),
            badge_bg: rgb(46, 30, 74),
            badge_text: rgb(216, 180, 254),
            primary_normal: rgb(124, 58, 237),
            primary_hover: rgb(139, 92, 246),
            primary_pressed: rgb(109, 40, 217),
        },
    }
}

/// Colors for a status banner tone.
#[derive(Debug, Clone, Copy)]
pub(crate) struct BannerPalette {
    pub bg: u32,
    pub border: u32,
    pub accent: u32,
    pub text: u32,
}

#[must_use]
pub(crate) const fn banner_palette(tone: BannerTone) -> BannerPalette {
    match tone {
        BannerTone::Info => BannerPalette {
            bg: rgb(19, 34, 56),
            border: rgb(41, 74, 118),
            accent: rgb(56, 189, 248),
            text: rgb(186, 230, 253),
        },
        BannerTone::Warning => BannerPalette {
            bg: rgb(52, 36, 16),
            border: rgb(120, 78, 22),
            accent: rgb(245, 158, 11),
            text: rgb(254, 240, 138),
        },
        BannerTone::Error => BannerPalette {
            bg: rgb(58, 24, 30),
            border: rgb(138, 45, 58),
            accent: rgb(248, 113, 113),
            text: rgb(254, 202, 202),
        },
    }
}

#[derive(Debug)]
pub(crate) struct OwnedFont(pub HFONT);
impl OwnedFont {
    pub fn create(face: &str, deci_points: i32, weight: u32, dpi: u32) -> Self {
        let wide = identity::wide(face);
        let height = font_height(deci_points, dpi);
        let weight = i32::try_from(weight).unwrap_or(400);
        // SAFETY: `wide` is NUL-terminated UTF-16; returned handle is owned by `OwnedFont`.
        let handle = unsafe {
            CreateFontW(
                height,
                0,
                0,
                0,
                weight,
                0,
                0,
                0,
                u32::from(DEFAULT_CHARSET),
                u32::from(OUT_DEFAULT_PRECIS),
                u32::from(CLIP_DEFAULT_PRECIS),
                u32::from(CLEARTYPE_QUALITY),
                u32::from(DEFAULT_PITCH | FF_DONTCARE),
                wide.as_ptr(),
            )
        };
        Self(handle)
    }
}
impl Drop for OwnedFont {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: frees only this owned GDI font handle.
            unsafe { DeleteObject(self.0) };
        }
    }
}

#[derive(Debug)]
pub(crate) struct OwnedBrush(pub HBRUSH);
impl OwnedBrush {
    pub fn solid(color: u32) -> Self {
        // SAFETY: creates a standalone GDI solid brush owned by `OwnedBrush`.
        Self(unsafe { CreateSolidBrush(color) })
    }
}
impl Drop for OwnedBrush {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: frees only this owned GDI brush handle.
            unsafe { DeleteObject(self.0) };
        }
    }
}

#[derive(Debug)]
pub(crate) struct OwnedPen(pub HPEN);
impl OwnedPen {
    pub fn solid(width: i32, color: u32) -> Self {
        // SAFETY: creates a standalone GDI pen owned by `OwnedPen`.
        Self(unsafe { CreatePen(PS_SOLID, width, color) })
    }
}
impl Drop for OwnedPen {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: frees only this owned GDI pen handle.
            unsafe { DeleteObject(self.0) };
        }
    }
}

#[derive(Debug)]
pub(crate) struct OwnedBitmap(pub HBITMAP);
impl Drop for OwnedBitmap {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: frees only this owned GDI bitmap handle.
            unsafe { DeleteObject(self.0) };
        }
    }
}

#[derive(Debug)]
pub(crate) struct OwnedMemDc(pub HDC);
impl Drop for OwnedMemDc {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: frees only this owned compatible memory DC.
            unsafe { DeleteDC(self.0) };
        }
    }
}

/// Complete DPI-scaled GDI font set owned by one approval window instance.
#[derive(Debug)]
pub(crate) struct WindowFonts {
    pub badge: OwnedFont,
    pub headline: OwnedFont,
    pub subtitle: OwnedFont,
    pub label: OwnedFont,
    pub value: OwnedFont,
    pub value_bold: OwnedFont,
    pub mono: OwnedFont,
    pub countdown: OwnedFont,
    pub button: OwnedFont,
    pub footer: OwnedFont,
}

impl WindowFonts {
    pub fn for_dpi(dpi: u32) -> Self {
        Self {
            badge: OwnedFont::create("Segoe UI", 80, FW_BOLD, dpi),
            headline: OwnedFont::create("Segoe UI", 145, FW_SEMIBOLD, dpi),
            subtitle: OwnedFont::create("Segoe UI", 95, FW_NORMAL, dpi),
            label: OwnedFont::create("Segoe UI", 80, FW_SEMIBOLD, dpi),
            value: OwnedFont::create("Segoe UI", 95, FW_NORMAL, dpi),
            value_bold: OwnedFont::create("Segoe UI", 95, FW_SEMIBOLD, dpi),
            mono: OwnedFont::create("Consolas", 95, FW_NORMAL, dpi),
            countdown: OwnedFont::create("Consolas", 100, FW_BOLD, dpi),
            button: OwnedFont::create("Segoe UI", 95, FW_SEMIBOLD, dpi),
            footer: OwnedFont::create("Segoe UI", 85, FW_NORMAL, dpi),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scale_and_font_height_respect_common_windows_dpi_steps() {
        assert_eq!(scale(100, 96), 100);
        assert_eq!(scale(100, 120), 125);
        assert_eq!(scale(100, 144), 150);
        assert_eq!(scale(100, 192), 200);
        assert_eq!(scale(-10, 144), -15);
        assert_eq!(font_height(90, 96), -12);
        assert_eq!(font_height(90, 144), -18);
        assert_eq!(rgb(0x12, 0x34, 0x56), 0x0056_3412);
    }
}
