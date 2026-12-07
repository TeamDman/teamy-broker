use super::approval_dialog_model::ApprovalButtonKind;
use super::approval_dialog_model::ApprovalDialogSpec;
use super::approval_dialog_model::DialogUiState;
use super::approval_dialog_model::FocusTarget;
use super::approval_window_layout::ButtonLayout;
use super::approval_window_layout::WindowLayout;
use super::approval_window_layout::rect;
use super::approval_window_theme::COLOR_BG;
use super::approval_window_theme::COLOR_CARD_BG;
use super::approval_window_theme::COLOR_CARD_BORDER;
use super::approval_window_theme::COLOR_DANGER_ROSE;
use super::approval_window_theme::COLOR_DENY_BORDER;
use super::approval_window_theme::COLOR_DENY_HOVER;
use super::approval_window_theme::COLOR_DENY_NORMAL;
use super::approval_window_theme::COLOR_DENY_PRESSED;
use super::approval_window_theme::COLOR_DISABLED_BG;
use super::approval_window_theme::COLOR_DISABLED_BORDER;
use super::approval_window_theme::COLOR_DISABLED_TEXT;
use super::approval_window_theme::COLOR_DIVIDER;
use super::approval_window_theme::COLOR_FOCUS_RING;
use super::approval_window_theme::COLOR_HEADER_BG;
use super::approval_window_theme::COLOR_INSET_BG;
use super::approval_window_theme::COLOR_PROGRESS_TRACK;
use super::approval_window_theme::COLOR_SUPPLY_HOVER;
use super::approval_window_theme::COLOR_SUPPLY_NORMAL;
use super::approval_window_theme::COLOR_SUPPLY_PRESSED;
use super::approval_window_theme::COLOR_TEXT_MUTED;
use super::approval_window_theme::COLOR_TEXT_PRIMARY;
use super::approval_window_theme::COLOR_TEXT_SECONDARY;
use super::approval_window_theme::COLOR_WARN_AMBER;
use super::approval_window_theme::OwnedBitmap;
use super::approval_window_theme::OwnedBrush;
use super::approval_window_theme::OwnedMemDc;
use super::approval_window_theme::OwnedPen;
use super::approval_window_theme::WindowFonts;
use super::approval_window_theme::banner_palette;
use super::approval_window_theme::mode_palette;
use super::approval_window_theme::scale;
use super::identity;
use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::Gdi::BitBlt;
use windows_sys::Win32::Graphics::Gdi::CreateCompatibleBitmap;
use windows_sys::Win32::Graphics::Gdi::CreateCompatibleDC;
use windows_sys::Win32::Graphics::Gdi::DT_CENTER;
use windows_sys::Win32::Graphics::Gdi::DT_EDITCONTROL;
use windows_sys::Win32::Graphics::Gdi::DT_LEFT;
use windows_sys::Win32::Graphics::Gdi::DT_NOPREFIX;
use windows_sys::Win32::Graphics::Gdi::DT_SINGLELINE;
use windows_sys::Win32::Graphics::Gdi::DT_VCENTER;
use windows_sys::Win32::Graphics::Gdi::DT_WORDBREAK;
use windows_sys::Win32::Graphics::Gdi::DrawTextW;
use windows_sys::Win32::Graphics::Gdi::FillRect;
use windows_sys::Win32::Graphics::Gdi::HDC;
use windows_sys::Win32::Graphics::Gdi::HFONT;
use windows_sys::Win32::Graphics::Gdi::RoundRect;
use windows_sys::Win32::Graphics::Gdi::SRCCOPY;
use windows_sys::Win32::Graphics::Gdi::SelectObject;
use windows_sys::Win32::Graphics::Gdi::SetBkMode;
use windows_sys::Win32::Graphics::Gdi::SetTextColor;
use windows_sys::Win32::Graphics::Gdi::TRANSPARENT;

/// Double-buffered paint of the entire custom approval window onto `target_dc`.
pub(crate) fn paint(
    target_dc: HDC,
    spec: &ApprovalDialogSpec,
    state: &DialogUiState,
    layout: &WindowLayout,
    fonts: &WindowFonts,
) {
    if target_dc.is_null() || layout.client_width <= 0 || layout.client_height <= 0 {
        return;
    }
    // SAFETY: creates a compatible off-screen DC matching `target_dc`.
    let mem_dc = OwnedMemDc(unsafe { CreateCompatibleDC(target_dc) });
    if mem_dc.0.is_null() {
        draw_scene(target_dc, spec, state, layout, fonts);
        return;
    }
    // SAFETY: creates a compatible off-screen bitmap sized to the client area.
    let bitmap = OwnedBitmap(unsafe {
        CreateCompatibleBitmap(target_dc, layout.client_width, layout.client_height)
    });
    if bitmap.0.is_null() {
        draw_scene(target_dc, spec, state, layout, fonts);
        return;
    }
    // SAFETY: selects our owned off-screen bitmap into our owned memory DC.
    let old_bitmap = unsafe { SelectObject(mem_dc.0, bitmap.0) };
    draw_scene(mem_dc.0, spec, state, layout, fonts);
    // SAFETY: copies the finished off-screen frame to the live window DC in one blit.
    let _ = unsafe {
        BitBlt(
            target_dc,
            0,
            0,
            layout.client_width,
            layout.client_height,
            mem_dc.0,
            0,
            0,
            SRCCOPY,
        )
    };
    // SAFETY: restores the prior bitmap before dropping `OwnedBitmap` and `OwnedMemDc`.
    unsafe { SelectObject(mem_dc.0, old_bitmap) };
}

pub(crate) fn draw_scene(
    hdc: HDC,
    spec: &ApprovalDialogSpec,
    state: &DialogUiState,
    layout: &WindowLayout,
    fonts: &WindowFonts,
) {
    // SAFETY: sets transparent text background on our owned DC.
    unsafe { SetBkMode(hdc, TRANSPARENT.cast_signed()) };
    fill_solid(
        hdc,
        rect(0, 0, layout.client_width, layout.client_height),
        COLOR_BG,
    );
    draw_header(hdc, spec, state, layout, fonts);
    draw_metadata_card(hdc, spec, layout, fonts);
    draw_banner(hdc, state, layout, fonts);
    draw_supply_panel(hdc, spec, state, layout, fonts);
    draw_text_wrapped(
        hdc,
        fonts.footer.0,
        &spec.footer_note,
        layout.footer_rect,
        COLOR_TEXT_MUTED,
    );
    for button in &layout.buttons {
        draw_button(hdc, button, spec, state, fonts, layout.dpi);
    }
}

fn draw_header(
    hdc: HDC,
    spec: &ApprovalDialogSpec,
    state: &DialogUiState,
    layout: &WindowLayout,
    fonts: &WindowFonts,
) {
    let palette = mode_palette(spec.mode);
    let dpi = layout.dpi;
    fill_solid(hdc, layout.header_rect, COLOR_HEADER_BG);
    fill_solid(
        hdc,
        rect(
            0,
            layout.header_rect.bottom - scale(1, dpi).max(1),
            layout.client_width,
            layout.header_rect.bottom,
        ),
        COLOR_DIVIDER,
    );
    fill_solid(hdc, layout.progress_track_rect, COLOR_PROGRESS_TRACK);

    let per_mille = i32::try_from(state.progress_per_mille()).unwrap_or(0);
    let fill_w = (layout.client_width * per_mille) / 1_000;
    let countdown_secs = state.countdown_seconds();
    let progress_color = if countdown_secs <= 7 {
        COLOR_DANGER_ROSE
    } else if countdown_secs <= 15 {
        COLOR_WARN_AMBER
    } else {
        palette.accent
    };
    if fill_w > 0 {
        fill_solid(
            hdc,
            rect(
                layout.progress_track_rect.left,
                layout.progress_track_rect.top,
                fill_w,
                layout.progress_track_rect.bottom,
            ),
            progress_color,
        );
    }

    let pill_radius = scale(10, dpi);
    draw_rounded_box(
        hdc,
        layout.badge_rect,
        pill_radius,
        palette.badge_bg,
        palette.accent,
        scale(1, dpi).max(1),
    );
    draw_text_centered(
        hdc,
        fonts.badge.0,
        &spec.badge,
        layout.badge_rect,
        palette.badge_text,
    );

    let countdown_text = format!("{countdown_secs}s left");
    let (countdown_border, countdown_fg) = if countdown_secs <= 7 {
        (COLOR_DANGER_ROSE, COLOR_DANGER_ROSE)
    } else if countdown_secs <= 15 {
        (COLOR_WARN_AMBER, COLOR_WARN_AMBER)
    } else {
        (COLOR_CARD_BORDER, COLOR_TEXT_SECONDARY)
    };
    draw_rounded_box(
        hdc,
        layout.countdown_rect,
        pill_radius,
        COLOR_INSET_BG,
        countdown_border,
        scale(1, dpi).max(1),
    );
    draw_text_centered(
        hdc,
        fonts.countdown.0,
        &countdown_text,
        layout.countdown_rect,
        countdown_fg,
    );
    draw_text_wrapped(
        hdc,
        fonts.headline.0,
        &spec.headline,
        layout.headline_rect,
        COLOR_TEXT_PRIMARY,
    );
    draw_text_wrapped(
        hdc,
        fonts.subtitle.0,
        &spec.subtitle,
        layout.subtitle_rect,
        COLOR_TEXT_SECONDARY,
    );
}

fn draw_metadata_card(
    hdc: HDC,
    spec: &ApprovalDialogSpec,
    layout: &WindowLayout,
    fonts: &WindowFonts,
) {
    let dpi = layout.dpi;
    draw_rounded_box(
        hdc,
        layout.card_rect,
        scale(12, dpi),
        COLOR_CARD_BG,
        COLOR_CARD_BORDER,
        scale(1, dpi).max(1),
    );
    for (row_spec, row_layout) in spec.rows.iter().zip(&layout.rows) {
        draw_text_single_left(
            hdc,
            fonts.label.0,
            &row_spec.label,
            row_layout.label_rect,
            COLOR_TEXT_MUTED,
        );
        if let Some(box_rect) = row_layout.value_box_rect {
            draw_rounded_box(
                hdc,
                box_rect,
                scale(6, dpi),
                COLOR_INSET_BG,
                COLOR_DIVIDER,
                scale(1, dpi).max(1),
            );
        }
        let value_font = if row_spec.monospace {
            fonts.mono.0
        } else if row_spec.emphasize {
            fonts.value_bold.0
        } else {
            fonts.value.0
        };
        let value_color = if row_spec.emphasize {
            COLOR_TEXT_PRIMARY
        } else {
            COLOR_TEXT_SECONDARY
        };
        draw_text_wrapped(
            hdc,
            value_font,
            &row_spec.value,
            row_layout.value_rect,
            value_color,
        );
        if let Some(divider_y) = row_layout.divider_y {
            let pad = scale(14, dpi);
            fill_solid(
                hdc,
                rect(
                    layout.card_rect.left + pad,
                    divider_y,
                    layout.card_rect.right - pad,
                    divider_y + scale(1, dpi).max(1),
                ),
                COLOR_DIVIDER,
            );
        }
    }
}

fn draw_banner(hdc: HDC, state: &DialogUiState, layout: &WindowLayout, fonts: &WindowFonts) {
    let (Some(banner), Some(box_rect), Some(txt_rect)) = (
        &state.status_banner,
        layout.banner_rect,
        layout.banner_text_rect,
    ) else {
        return;
    };
    let dpi = layout.dpi;
    let tone = banner_palette(banner.tone);
    draw_rounded_box(
        hdc,
        box_rect,
        scale(8, dpi),
        tone.bg,
        tone.border,
        scale(1, dpi).max(1),
    );
    let inset_x = scale(7, dpi);
    let inset_y = scale(6, dpi);
    let stripe_w = scale(4, dpi).max(3);
    draw_rounded_box(
        hdc,
        rect(
            box_rect.left + inset_x,
            box_rect.top + inset_y,
            box_rect.left + inset_x + stripe_w,
            box_rect.bottom - inset_y,
        ),
        scale(2, dpi).max(1),
        tone.accent,
        tone.accent,
        1,
    );
    draw_text_wrapped(hdc, fonts.subtitle.0, &banner.text, txt_rect, tone.text);
}

fn draw_supply_panel(
    hdc: HDC,
    spec: &ApprovalDialogSpec,
    state: &DialogUiState,
    layout: &WindowLayout,
    fonts: &WindowFonts,
) {
    let (Some(panel_rect), Some(title_rect), Some(hint_rect), Some(edit_rect)) = (
        layout.supply_panel_rect,
        layout.supply_title_rect,
        layout.supply_hint_rect,
        layout.supply_edit_rect,
    ) else {
        return;
    };
    let dpi = layout.dpi;
    draw_rounded_box(
        hdc,
        panel_rect,
        scale(10, dpi),
        COLOR_CARD_BG,
        COLOR_CARD_BORDER,
        scale(1, dpi).max(1),
    );
    draw_text_single_left(
        hdc,
        fonts.label.0,
        "MANUAL CREDENTIAL SUPPLY · CAPTURE EXCLUDED",
        title_rect,
        COLOR_TEXT_MUTED,
    );
    draw_text_wrapped(
        hdc,
        fonts.footer.0,
        &spec.supply_hint,
        hint_rect,
        COLOR_TEXT_SECONDARY,
    );
    let input_focused = state.focused == FocusTarget::SecretInput;
    let frame_pad = scale(2, dpi).max(1);
    draw_rounded_box(
        hdc,
        rect(
            edit_rect.left - frame_pad,
            edit_rect.top - frame_pad,
            edit_rect.right + frame_pad,
            edit_rect.bottom + frame_pad,
        ),
        scale(6, dpi),
        COLOR_INSET_BG,
        if input_focused {
            COLOR_FOCUS_RING
        } else {
            COLOR_CARD_BORDER
        },
        if input_focused {
            scale(2, dpi).max(2)
        } else {
            scale(1, dpi).max(1)
        },
    );
}

fn draw_button(
    hdc: HDC,
    button: &ButtonLayout,
    spec: &ApprovalDialogSpec,
    state: &DialogUiState,
    fonts: &WindowFonts,
    dpi: u32,
) {
    let enabled = state.is_button_enabled(button.kind);
    let hovered = enabled && state.hovered == Some(button.kind);
    let pressed = enabled && state.pressed == Some(button.kind);
    let focused = enabled && state.focused == FocusTarget::Button(button.kind);
    let palette = mode_palette(spec.mode);

    let (bg, border, text_color) = if enabled {
        match button.kind {
            ApprovalButtonKind::Approve => {
                let bg = if pressed {
                    palette.primary_pressed
                } else if hovered {
                    palette.primary_hover
                } else {
                    palette.primary_normal
                };
                (bg, bg, COLOR_TEXT_PRIMARY)
            }
            ApprovalButtonKind::Supply => {
                let bg = if pressed {
                    COLOR_SUPPLY_PRESSED
                } else if hovered {
                    COLOR_SUPPLY_HOVER
                } else {
                    COLOR_SUPPLY_NORMAL
                };
                (bg, bg, COLOR_TEXT_PRIMARY)
            }
            ApprovalButtonKind::Deny => {
                let bg = if pressed {
                    COLOR_DENY_PRESSED
                } else if hovered {
                    COLOR_DENY_HOVER
                } else {
                    COLOR_DENY_NORMAL
                };
                (bg, COLOR_DENY_BORDER, COLOR_TEXT_PRIMARY)
            }
        }
    } else {
        (
            COLOR_DISABLED_BG,
            COLOR_DISABLED_BORDER,
            COLOR_DISABLED_TEXT,
        )
    };

    let radius = scale(8, dpi);
    if focused {
        let halo_pad = scale(3, dpi).max(3);
        let halo_width = scale(2, dpi).max(2);
        draw_rounded_box(
            hdc,
            rect(
                button.rect.left - halo_pad,
                button.rect.top - halo_pad,
                button.rect.right + halo_pad,
                button.rect.bottom + halo_pad,
            ),
            radius + scale(2, dpi),
            COLOR_BG,
            COLOR_FOCUS_RING,
            halo_width,
        );
    }
    draw_rounded_box(hdc, button.rect, radius, bg, border, scale(1, dpi).max(1));
    let mut text_rect = button.rect;
    if pressed {
        let shift = scale(1, dpi).max(1);
        text_rect.top += shift;
        text_rect.bottom += shift;
    }
    draw_text_centered(hdc, fonts.button.0, &button.label, text_rect, text_color);
}

fn fill_solid(hdc: HDC, area: RECT, color: u32) {
    let brush = OwnedBrush::solid(color);
    // SAFETY: `area` is live and `brush` is an owned solid GDI brush.
    unsafe { FillRect(hdc, &raw const area, brush.0) };
}

fn draw_rounded_box(
    hdc: HDC,
    area: RECT,
    radius: i32,
    fill_color: u32,
    border_color: u32,
    border_width: i32,
) {
    let brush = OwnedBrush::solid(fill_color);
    let pen = OwnedPen::solid(border_width.max(1), border_color);
    // SAFETY: selects our owned brush into our owned DC.
    let old_brush = unsafe { SelectObject(hdc, brush.0) };
    // SAFETY: selects our owned pen into our owned DC.
    let old_pen = unsafe { SelectObject(hdc, pen.0) };
    let ellipse = (radius * 2).max(2);
    // SAFETY: draws a rounded rectangle into our owned DC with live selected GDI objects.
    let _ = unsafe {
        RoundRect(
            hdc,
            area.left,
            area.top,
            area.right,
            area.bottom,
            ellipse,
            ellipse,
        )
    };
    // SAFETY: restores the DC's prior pen before dropping `OwnedPen`.
    unsafe { SelectObject(hdc, old_pen) };
    // SAFETY: restores the DC's prior brush before dropping `OwnedBrush`.
    unsafe { SelectObject(hdc, old_brush) };
}

fn draw_text_centered(hdc: HDC, font: HFONT, text: &str, mut area: RECT, color: u32) {
    let wide = identity::wide(text);
    // SAFETY: selects our owned font into our owned DC.
    let old_font = unsafe { SelectObject(hdc, font) };
    // SAFETY: sets text foreground color on our owned DC.
    unsafe { SetTextColor(hdc, color) };
    let len = i32::try_from(wide.len().saturating_sub(1)).unwrap_or(0);
    // SAFETY: `wide` and `area` stay live for the synchronous GDI draw call.
    let _ = unsafe {
        DrawTextW(
            hdc,
            wide.as_ptr(),
            len,
            &raw mut area,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        )
    };
    // SAFETY: restores the DC's prior font.
    unsafe { SelectObject(hdc, old_font) };
}

fn draw_text_single_left(hdc: HDC, font: HFONT, text: &str, mut area: RECT, color: u32) {
    let wide = identity::wide(text);
    // SAFETY: selects our owned font into our owned DC.
    let old_font = unsafe { SelectObject(hdc, font) };
    // SAFETY: sets text foreground color on our owned DC.
    unsafe { SetTextColor(hdc, color) };
    let len = i32::try_from(wide.len().saturating_sub(1)).unwrap_or(0);
    // SAFETY: `wide` and `area` stay live for the synchronous GDI draw call.
    let _ = unsafe {
        DrawTextW(
            hdc,
            wide.as_ptr(),
            len,
            &raw mut area,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        )
    };
    // SAFETY: restores the DC's prior font.
    unsafe { SelectObject(hdc, old_font) };
}

fn draw_text_wrapped(hdc: HDC, font: HFONT, text: &str, mut area: RECT, color: u32) {
    let wide = identity::wide(text);
    // SAFETY: selects our owned font into our owned DC.
    let old_font = unsafe { SelectObject(hdc, font) };
    // SAFETY: sets text foreground color on our owned DC.
    unsafe { SetTextColor(hdc, color) };
    let len = i32::try_from(wide.len().saturating_sub(1)).unwrap_or(0);
    // SAFETY: `wide` and `area` stay live for the synchronous GDI draw call.
    let _ = unsafe {
        DrawTextW(
            hdc,
            wide.as_ptr(),
            len,
            &raw mut area,
            DT_LEFT | DT_WORDBREAK | DT_EDITCONTROL | DT_NOPREFIX,
        )
    };
    // SAFETY: restores the DC's prior font.
    unsafe { SelectObject(hdc, old_font) };
}

#[cfg(test)]
pub(crate) fn render_offscreen_bmp(
    spec: &ApprovalDialogSpec,
    state: &DialogUiState,
    dpi: u32,
) -> Vec<u8> {
    use std::mem;
    use std::ptr;
    use std::slice;
    use windows_sys::Win32::Graphics::Gdi::BI_RGB;
    use windows_sys::Win32::Graphics::Gdi::BITMAPINFO;
    use windows_sys::Win32::Graphics::Gdi::BITMAPINFOHEADER;
    use windows_sys::Win32::Graphics::Gdi::CreateDIBSection;
    use windows_sys::Win32::Graphics::Gdi::DIB_RGB_COLORS;

    let fonts = WindowFonts::for_dpi(dpi);
    let layout = WindowLayout::compute(spec, state, dpi, &fonts);
    let width = layout.client_width;
    let height = layout.client_height;

    // SAFETY: creates a screen-compatible memory DC for off-screen rendering in tests.
    let mem_dc = OwnedMemDc(unsafe { CreateCompatibleDC(ptr::null_mut()) });
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: u32::try_from(mem::size_of::<BITMAPINFOHEADER>()).unwrap_or(40),
            biWidth: width,
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            biSizeImage: 0,
            biXPelsPerMeter: 0,
            biYPelsPerMeter: 0,
            biClrUsed: 0,
            biClrImportant: 0,
        },
        bmiColors: Default::default(),
    };
    let mut bits = ptr::null_mut();
    // SAFETY: valid initialized BITMAPINFO and writable pixel pointer output; handle owned below.
    let dib = OwnedBitmap(unsafe {
        CreateDIBSection(
            mem_dc.0,
            &raw const info,
            DIB_RGB_COLORS,
            &raw mut bits,
            ptr::null_mut(),
            0,
        )
    });
    assert!(!dib.0.is_null() && !bits.is_null());
    // SAFETY: selects our owned DIB into our owned memory DC.
    let old = unsafe { SelectObject(mem_dc.0, dib.0) };
    draw_scene(mem_dc.0, spec, state, &layout, &fonts);
    let pixel_bytes = usize::try_from(width * height * 4).unwrap_or(0);
    // SAFETY: `bits` points to `width * height * 4` contiguous BGRA bytes allocated by `CreateDIBSection`.
    let pixels = unsafe { slice::from_raw_parts(bits.cast::<u8>(), pixel_bytes) }.to_vec();
    // SAFETY: restores the prior bitmap object before dropping `dib` and `mem_dc`.
    unsafe { SelectObject(mem_dc.0, old) };

    let file_size = u32::try_from(54 + pixels.len()).unwrap_or(0);
    let mut bmp = Vec::with_capacity(54 + pixels.len());
    bmp.extend_from_slice(b"BM");
    bmp.extend_from_slice(&file_size.to_le_bytes());
    bmp.extend_from_slice(&0_u32.to_le_bytes());
    bmp.extend_from_slice(&54_u32.to_le_bytes());
    bmp.extend_from_slice(&40_u32.to_le_bytes());
    bmp.extend_from_slice(&width.to_le_bytes());
    bmp.extend_from_slice(&(-height).to_le_bytes());
    bmp.extend_from_slice(&1_u16.to_le_bytes());
    bmp.extend_from_slice(&32_u16.to_le_bytes());
    bmp.extend_from_slice(&0_u32.to_le_bytes());
    bmp.extend_from_slice(&u32::try_from(pixels.len()).unwrap_or(0).to_le_bytes());
    bmp.extend_from_slice(&0_i32.to_le_bytes());
    bmp.extend_from_slice(&0_i32.to_le_bytes());
    bmp.extend_from_slice(&0_u32.to_le_bytes());
    bmp.extend_from_slice(&0_u32.to_le_bytes());
    bmp.extend_from_slice(&pixels);
    bmp
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::approval_dialog_model::ApprovalDialogMode;
    use crate::platform::approval_dialog_model::ApprovalMetadataRow;

    #[test]
    fn offscreen_paint_produces_non_uniform_bmp_frame() {
        let spec = ApprovalDialogSpec {
            mode: ApprovalDialogMode::Credential,
            window_title: "teamy-broker item approval".into(),
            badge: "CREDENTIAL REQUEST".into(),
            headline: "Approve credential access".into(),
            subtitle: "Fixed 15-minute hard lease from approval.".into(),
            rows: vec![ApprovalMetadataRow {
                label: "SECRET REF".into(),
                value: "op://YourVault/YourItem/credential".into(),
                monospace: true,
                emphasize: true,
            }],
            initial_banner: None,
            approve_label: "Use desktop 1Password".into(),
            deny_label: "Deny".into(),
            supply_label: "Send entered credential".into(),
            supply_hint: "Masked input".into(),
            footer_note: "Closing or timing out denies.".into(),
            show_supply_section: false,
        };
        let state = DialogUiState::new(&spec, false);
        let bmp = render_offscreen_bmp(&spec, &state, 96);
        assert_eq!(&bmp[..2], b"BM");
        assert!(bmp.len() > 54);
        let pixels = &bmp[54..];
        assert!(
            pixels
                .as_chunks::<4>()
                .0
                .iter()
                .any(|px| px[..3] != pixels[..3])
        );
    }

    #[test]
    #[ignore = "opt-in visual QA snapshot dump into TEAMY_BROKER_RENDER_QA_DIR"]
    fn dump_visual_qa_snapshots() {
        use crate::platform::approval_dialog_model::ApprovalButtonKind;
        use crate::platform::native_approval::build_credential_spec;
        use crate::platform::native_approval::build_preview_spec;
        use crate::protocol::AcquireRequest;
        use crate::protocol::Backend;
        use std::env;
        use std::fs;
        use std::path::PathBuf;

        let out_dir = PathBuf::from(
            env::var_os("TEAMY_BROKER_RENDER_QA_DIR").expect("set TEAMY_BROKER_RENDER_QA_DIR"),
        );
        fs::create_dir_all(&out_dir).unwrap();

        let request = AcquireRequest {
            account: "my.1password.com".into(),
            secret_ref: "op://YourVault/fish-audio/credential".into(),
            purpose: "Synthesize preview narration for the local multi-provider TTS studio.".into(),
            requesting_app: "teamy-tts".into(),
            destination: "https://api.example.invalid/v1/tts".into(),
            backend: Backend::Memory,
        };

        // 1. Live credential approval (100% DPI, Deny focused, Approve hovered, 44s remaining)
        let live_spec = build_credential_spec(&request, 14820, false, false, false);
        let mut live_state = DialogUiState::new(&live_spec, false);
        live_state.remaining_ms = 44_000;
        live_state.hovered = Some(ApprovalButtonKind::Approve);
        fs::write(
            out_dir.join("01-credential-100dpi.bmp"),
            render_offscreen_bmp(&live_spec, &live_state, 96),
        )
        .unwrap();

        // 2. Fixture + manual supply + warning countdown (100% DPI, 12s remaining)
        let fixture_spec = build_credential_spec(&request, 14820, true, true, true);
        let mut fixture_state = DialogUiState::new(&fixture_spec, true);
        fixture_state.remaining_ms = 12_000;
        fs::write(
            out_dir.join("02-fixture-supply-100dpi.bmp"),
            render_offscreen_bmp(&fixture_spec, &fixture_state, 96),
        )
        .unwrap();

        // 3. Resident preview dummy (150% DPI, 55s remaining)
        let preview_spec = build_preview_spec(2048);
        let mut preview_state = DialogUiState::new(&preview_spec, false);
        preview_state.remaining_ms = 55_000;
        fs::write(
            out_dir.join("03-preview-150dpi.bmp"),
            render_offscreen_bmp(&preview_spec, &preview_state, 144),
        )
        .unwrap();
    }
}
