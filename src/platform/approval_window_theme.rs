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

/// Linearly blend `fg` over `bg` using an 8-bit coverage value (`0` = `bg`, `255` = `fg`).
#[must_use]
pub(crate) const fn blend_rgb(fg: u32, bg: u32, alpha: u8) -> u32 {
    let a = alpha as u32;
    let inv = 255 - a;
    let r = (((fg & 0xFF) * a) + ((bg & 0xFF) * inv) + 127) / 255;
    let g = ((((fg >> 8) & 0xFF) * a) + (((bg >> 8) & 0xFF) * inv) + 127) / 255;
    let b = ((((fg >> 16) & 0xFF) * a) + (((bg >> 16) & 0xFF) * inv) + 127) / 255;
    (r & 0xFF) | ((g & 0xFF) << 8) | ((b & 0xFF) << 16)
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

/// Convert a tenth-of-a-point font size (e.g. `140` = `14.0pt`) to negative Win32 character height.
#[must_use]
pub(crate) fn font_height(deci_points: i32, dpi: u32) -> i32 {
    let clamped = i32::try_from(dpi.clamp(72, 480)).unwrap_or(96);
    -((deci_points * clamped + 360) / 720)
}

// Restrained native Windows 11 dark-mode neutral palette.
pub(crate) const COLOR_BG: u32 = rgb(30, 30, 30);
pub(crate) const COLOR_FOOTER_BG: u32 = rgb(24, 24, 24);
pub(crate) const COLOR_INPUT_BG: u32 = rgb(20, 20, 20);
pub(crate) const COLOR_INPUT_BORDER: u32 = rgb(69, 69, 69);
pub(crate) const COLOR_DIVIDER: u32 = rgb(46, 46, 46);
pub(crate) const COLOR_TEXT_PRIMARY: u32 = rgb(243, 243, 243);
pub(crate) const COLOR_TEXT_SECONDARY: u32 = rgb(200, 200, 200);
pub(crate) const COLOR_TEXT_MUTED: u32 = rgb(150, 150, 150);
pub(crate) const COLOR_FOCUS_RING: u32 = rgb(235, 235, 235);

pub(crate) const COLOR_PROGRESS_TRACK: u32 = rgb(44, 44, 44);
pub(crate) const COLOR_WARN_AMBER: u32 = rgb(224, 163, 54);
pub(crate) const COLOR_DANGER_RED: u32 = rgb(224, 82, 82);

pub(crate) const COLOR_SECONDARY_NORMAL: u32 = rgb(43, 43, 43);
pub(crate) const COLOR_SECONDARY_HOVER: u32 = rgb(54, 54, 54);
pub(crate) const COLOR_SECONDARY_PRESSED: u32 = rgb(36, 36, 36);
pub(crate) const COLOR_SECONDARY_BORDER: u32 = rgb(78, 78, 78);

pub(crate) const COLOR_DISABLED_BG: u32 = rgb(36, 36, 36);
pub(crate) const COLOR_DISABLED_TEXT: u32 = rgb(132, 132, 132);
pub(crate) const COLOR_DISABLED_BORDER: u32 = rgb(54, 54, 54);

/// Mode-dependent restrained accent colors.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ModePalette {
    pub progress_accent: u32,
    pub window_border: u32,
    pub notice_bg: u32,
    pub notice_border: u32,
    pub notice_text: u32,
    pub primary_normal: u32,
    pub primary_hover: u32,
    pub primary_pressed: u32,
}

#[must_use]
pub(crate) const fn mode_palette(mode: ApprovalDialogMode) -> ModePalette {
    match mode {
        ApprovalDialogMode::Credential => ModePalette {
            progress_accent: rgb(76, 194, 255),
            window_border: rgb(62, 62, 62),
            notice_bg: rgb(38, 38, 38),
            notice_border: rgb(68, 68, 68),
            notice_text: COLOR_TEXT_SECONDARY,
            primary_normal: rgb(0, 120, 212),
            primary_hover: rgb(22, 134, 222),
            primary_pressed: rgb(0, 102, 180),
        },
        ApprovalDialogMode::AppSigning => ModePalette {
            progress_accent: rgb(45, 184, 166),
            window_border: rgb(52, 138, 128),
            notice_bg: rgb(22, 46, 44),
            notice_border: rgb(42, 114, 106),
            notice_text: rgb(164, 238, 228),
            primary_normal: rgb(16, 132, 118),
            primary_hover: rgb(24, 152, 136),
            primary_pressed: rgb(12, 108, 96),
        },
        ApprovalDialogMode::ServiceUpdateSigning => ModePalette {
            progress_accent: COLOR_DANGER_RED,
            window_border: rgb(176, 60, 60),
            notice_bg: rgb(56, 26, 28),
            notice_border: rgb(156, 54, 58),
            notice_text: rgb(252, 198, 198),
            primary_normal: rgb(186, 48, 52),
            primary_hover: rgb(208, 62, 66),
            primary_pressed: rgb(154, 38, 42),
        },
        ApprovalDialogMode::LocalTlsCertificate => ModePalette {
            progress_accent: rgb(232, 168, 56),
            window_border: rgb(184, 128, 38),
            notice_bg: rgb(54, 40, 20),
            notice_border: rgb(164, 114, 34),
            notice_text: rgb(252, 222, 152),
            primary_normal: rgb(184, 120, 20),
            primary_hover: rgb(206, 138, 28),
            primary_pressed: rgb(152, 98, 16),
        },
        ApprovalDialogMode::SyntheticFixture | ApprovalDialogMode::PreviewDummy => ModePalette {
            progress_accent: rgb(217, 155, 38),
            window_border: rgb(155, 112, 34),
            notice_bg: rgb(52, 41, 22),
            notice_border: rgb(120, 88, 30),
            notice_text: rgb(245, 215, 138),
            primary_normal: rgb(176, 118, 18),
            primary_hover: rgb(196, 134, 26),
            primary_pressed: rgb(148, 98, 14),
        },
    }
}

/// Colors for a dynamic status line.
#[derive(Debug, Clone, Copy)]
pub(crate) struct BannerPalette {
    pub bg: u32,
    pub accent: u32,
    pub text: u32,
}

#[must_use]
pub(crate) const fn banner_palette(tone: BannerTone) -> BannerPalette {
    match tone {
        BannerTone::Info => BannerPalette {
            bg: rgb(35, 42, 50),
            accent: rgb(76, 194, 255),
            text: rgb(214, 232, 245),
        },
        BannerTone::Warning => BannerPalette {
            bg: rgb(48, 40, 24),
            accent: rgb(224, 163, 54),
            text: rgb(245, 222, 162),
        },
        BannerTone::Error => BannerPalette {
            bg: rgb(52, 30, 32),
            accent: rgb(224, 82, 82),
            text: rgb(246, 196, 196),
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
    pub notice: OwnedFont,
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
            notice: OwnedFont::create("Segoe UI", 85, FW_SEMIBOLD, dpi),
            headline: OwnedFont::create("Segoe UI", 135, FW_SEMIBOLD, dpi),
            subtitle: OwnedFont::create("Segoe UI", 95, FW_NORMAL, dpi),
            label: OwnedFont::create("Segoe UI", 90, FW_NORMAL, dpi),
            value: OwnedFont::create("Segoe UI", 95, FW_NORMAL, dpi),
            value_bold: OwnedFont::create("Segoe UI", 95, FW_SEMIBOLD, dpi),
            mono: OwnedFont::create("Consolas", 95, FW_NORMAL, dpi),
            countdown: OwnedFont::create("Consolas", 95, FW_BOLD, dpi),
            button: OwnedFont::create("Segoe UI", 95, FW_SEMIBOLD, dpi),
            footer: OwnedFont::create("Segoe UI", 85, FW_NORMAL, dpi),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scale_font_height_and_blend_work_across_dpi_steps() {
        assert_eq!(scale(100, 96), 100);
        assert_eq!(scale(100, 120), 125);
        assert_eq!(scale(100, 144), 150);
        assert_eq!(scale(100, 192), 200);
        assert_eq!(scale(-10, 144), -15);
        assert_eq!(font_height(90, 96), -12);
        assert_eq!(font_height(90, 144), -18);
        assert_eq!(rgb(0x12, 0x34, 0x56), 0x0056_3412);
        assert_eq!(
            blend_rgb(rgb(255, 0, 100), rgb(0, 200, 100), 0),
            rgb(0, 200, 100)
        );
        assert_eq!(
            blend_rgb(rgb(255, 0, 100), rgb(0, 200, 100), 255),
            rgb(255, 0, 100)
        );
        assert_eq!(
            blend_rgb(rgb(200, 100, 0), rgb(100, 200, 0), 128),
            rgb(150, 150, 0)
        );
    }
}
