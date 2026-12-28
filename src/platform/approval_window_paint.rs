use super::approval_dialog_model::ApprovalButtonKind;
use super::approval_dialog_model::ApprovalDialogSpec;
use super::approval_dialog_model::DialogUiState;
use super::approval_dialog_model::EXTEND_TIMEOUT_LABEL;
use super::approval_dialog_model::FocusTarget;
use super::approval_window_layout::ButtonLayout;
use super::approval_window_layout::WindowLayout;
use super::approval_window_layout::rect;
use super::approval_window_theme::COLOR_BG;
use super::approval_window_theme::COLOR_DANGER_RED;
use super::approval_window_theme::COLOR_DISABLED_BG;
use super::approval_window_theme::COLOR_DISABLED_BORDER;
use super::approval_window_theme::COLOR_DISABLED_TEXT;
use super::approval_window_theme::COLOR_DIVIDER;
use super::approval_window_theme::COLOR_FOCUS_RING;
use super::approval_window_theme::COLOR_FOOTER_BG;
use super::approval_window_theme::COLOR_INPUT_BG;
use super::approval_window_theme::COLOR_INPUT_BORDER;
use super::approval_window_theme::COLOR_PROGRESS_TRACK;
use super::approval_window_theme::COLOR_SECONDARY_BORDER;
use super::approval_window_theme::COLOR_SECONDARY_HOVER;
use super::approval_window_theme::COLOR_SECONDARY_NORMAL;
use super::approval_window_theme::COLOR_SECONDARY_PRESSED;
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
use super::approval_window_theme::blend_rgb;
use super::approval_window_theme::mode_palette;
use super::approval_window_theme::scale;
use super::extend_timeout_button_state::ExtendTimeoutButtonState;
use super::identity;
use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::Gdi::BitBlt;
use windows_sys::Win32::Graphics::Gdi::CreateCompatibleBitmap;
use windows_sys::Win32::Graphics::Gdi::CreateCompatibleDC;
use windows_sys::Win32::Graphics::Gdi::DT_CALCRECT;
use windows_sys::Win32::Graphics::Gdi::DT_CENTER;
use windows_sys::Win32::Graphics::Gdi::DT_EDITCONTROL;
use windows_sys::Win32::Graphics::Gdi::DT_LEFT;
use windows_sys::Win32::Graphics::Gdi::DT_NOPREFIX;
use windows_sys::Win32::Graphics::Gdi::DT_RIGHT;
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

/// Zero-overdraw sub-pixel paint of the top countdown progress strip.
///
/// Called both inside full repaints and on fast partial-dirty-rect 60 FPS frames.
pub(crate) fn paint_progress_strip(
    hdc: HDC,
    spec: &ApprovalDialogSpec,
    state: &DialogUiState,
    layout: &WindowLayout,
) {
    let track = layout.progress_track_rect;
    let track_w = track.right - track.left;
    if hdc.is_null() || track_w <= 0 || track.bottom <= track.top {
        return;
    }
    let palette = mode_palette(spec.mode);
    let countdown_secs = state.countdown_seconds();
    let progress_color = if countdown_secs <= 7 {
        COLOR_DANGER_RED
    } else if countdown_secs <= 15 {
        COLOR_WARN_AMBER
    } else {
        palette.progress_accent
    };
    let (full_px, edge_alpha) = state.progress_subpixel(track_w);
    let filled_end = (track.left + full_px).min(track.right);
    if filled_end > track.left {
        fill_solid(
            hdc,
            rect(track.left, track.top, filled_end, track.bottom),
            progress_color,
        );
    }
    let remainder_left = if edge_alpha > 0 && filled_end < track.right {
        let edge_color = blend_rgb(progress_color, COLOR_PROGRESS_TRACK, edge_alpha);
        fill_solid(
            hdc,
            rect(filled_end, track.top, filled_end + 1, track.bottom),
            edge_color,
        );
        filled_end + 1
    } else {
        filled_end
    };
    if remainder_left < track.right {
        fill_solid(
            hdc,
            rect(remainder_left, track.top, track.right, track.bottom),
            COLOR_PROGRESS_TRACK,
        );
    }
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
    draw_metadata_rows(hdc, spec, state, layout, fonts);
    draw_duration_section(hdc, spec, state, layout, fonts);
    draw_banner(hdc, state, layout, fonts);
    draw_supply_section(hdc, spec, state, layout, fonts);
    draw_footer_bar(hdc, spec, state, layout, fonts);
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
    let margin = layout.headline_rect.left;
    let line_h = scale(1, dpi).max(1);

    paint_progress_strip(hdc, spec, state, layout);

    if let (Some(notice), Some(notice_rect)) = (&spec.mode_notice, layout.mode_notice_rect) {
        draw_rounded_box(
            hdc,
            notice_rect,
            scale(4, dpi).max(2),
            palette.notice_bg,
            palette.notice_border,
            line_h,
        );
        draw_text_centered(
            hdc,
            fonts.notice.0,
            notice,
            notice_rect,
            palette.notice_text,
        );
    }

    let countdown_secs = state.countdown_seconds();
    let countdown_text = state.countdown_label();
    let countdown_fg = if countdown_secs <= 7 {
        COLOR_DANGER_RED
    } else if countdown_secs <= 15 {
        COLOR_WARN_AMBER
    } else {
        COLOR_TEXT_MUTED
    };
    draw_text_single_right(
        hdc,
        fonts.countdown.0,
        &countdown_text,
        layout.countdown_rect,
        countdown_fg,
    );
    draw_extend_timeout_pill(hdc, state, layout, fonts);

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
        state.effective_subtitle(spec),
        layout.subtitle_rect,
        COLOR_TEXT_SECONDARY,
    );
    let started_text = state.started_elapsed_label();
    if let Some(ext) = state.extension_label() {
        let prefix = format!("{started_text} \u{00b7} ");
        let prefix_w = measure_single_line_width(hdc, fonts.footer.0, &prefix);
        draw_text_single_left(
            hdc,
            fonts.footer.0,
            &prefix,
            layout.timing_rect,
            COLOR_TEXT_MUTED,
        );
        let ext_left = (layout.timing_rect.left + prefix_w).min(layout.timing_rect.right);
        if ext_left < layout.timing_rect.right {
            draw_text_single_left(
                hdc,
                fonts.notice.0,
                &ext,
                rect(
                    ext_left,
                    layout.timing_rect.top,
                    layout.timing_rect.right,
                    layout.timing_rect.bottom,
                ),
                palette.progress_accent,
            );
        }
    } else {
        draw_text_single_left(
            hdc,
            fonts.footer.0,
            &started_text,
            layout.timing_rect,
            COLOR_TEXT_MUTED,
        );
    }
    fill_solid(
        hdc,
        rect(
            margin,
            layout.header_divider_y,
            layout.client_width - margin,
            layout.header_divider_y + line_h,
        ),
        COLOR_DIVIDER,
    );
}

fn draw_extend_timeout_pill(
    hdc: HDC,
    state: &DialogUiState,
    layout: &WindowLayout,
    fonts: &WindowFonts,
) {
    let dpi = layout.dpi;
    let line_h = scale(1, dpi).max(1);
    let area = layout.extend_timeout_rect;
    let radius = scale(4, dpi).max(2);
    let focused = state.extend_timeout.is_enabled() && state.focused == FocusTarget::ExtendTimeout;
    let (bg, border, text_color) = match state.extend_timeout {
        ExtendTimeoutButtonState::Disabled => (
            COLOR_DISABLED_BG,
            COLOR_DISABLED_BORDER,
            COLOR_DISABLED_TEXT,
        ),
        ExtendTimeoutButtonState::Pressed => (
            COLOR_SECONDARY_PRESSED,
            COLOR_SECONDARY_BORDER,
            COLOR_TEXT_PRIMARY,
        ),
        ExtendTimeoutButtonState::Hovered => (
            COLOR_SECONDARY_HOVER,
            COLOR_SECONDARY_BORDER,
            COLOR_TEXT_PRIMARY,
        ),
        ExtendTimeoutButtonState::Idle => (
            COLOR_SECONDARY_NORMAL,
            COLOR_SECONDARY_BORDER,
            COLOR_TEXT_SECONDARY,
        ),
    };
    if focused {
        let halo_pad = scale(2, dpi).max(2);
        let halo_width = scale(2, dpi).max(2);
        draw_rounded_box(
            hdc,
            rect(
                area.left - halo_pad,
                area.top - halo_pad,
                area.right + halo_pad,
                area.bottom + halo_pad,
            ),
            radius + scale(2, dpi),
            COLOR_BG,
            COLOR_FOCUS_RING,
            halo_width,
        );
    }
    draw_rounded_box(hdc, area, radius, bg, border, line_h);
    let mut text_rect = area;
    if state.extend_timeout.is_pressed() {
        let shift = scale(1, dpi).max(1);
        text_rect.top += shift;
        text_rect.bottom += shift;
    }
    draw_text_centered(
        hdc,
        fonts.notice.0,
        EXTEND_TIMEOUT_LABEL,
        text_rect,
        text_color,
    );
}

fn draw_metadata_rows(
    hdc: HDC,
    spec: &ApprovalDialogSpec,
    state: &DialogUiState,
    layout: &WindowLayout,
    fonts: &WindowFonts,
) {
    let dpi = layout.dpi;
    let line_h = scale(1, dpi).max(1);
    let margin = layout.headline_rect.left;
    let pill_radius = scale(4, dpi).max(2);
    for (index, (row_spec, row_layout)) in spec.rows.iter().zip(&layout.rows).enumerate() {
        draw_text_single_left(
            hdc,
            fonts.label.0,
            &row_spec.label,
            row_layout.label_rect,
            COLOR_TEXT_MUTED,
        );
        let revealed = state.is_row_revealed(index);
        let masked_inactive = row_spec.is_revealable() && !revealed;
        let value_font = if masked_inactive {
            if row_spec.emphasize {
                fonts.value_bold.0
            } else {
                fonts.value.0
            }
        } else if row_spec.monospace {
            fonts.mono.0
        } else if row_spec.emphasize {
            fonts.value_bold.0
        } else {
            fonts.value.0
        };
        let value_color = if masked_inactive && !row_spec.emphasize {
            COLOR_TEXT_MUTED
        } else if row_spec.emphasize {
            COLOR_TEXT_PRIMARY
        } else {
            COLOR_TEXT_SECONDARY
        };
        draw_text_wrapped(
            hdc,
            value_font,
            row_spec.display_text(revealed),
            row_layout.value_rect,
            value_color,
        );
        if let Some(pill_rect) = row_layout.reveal_rect {
            let hovered = state.hovered_reveal == Some(index);
            let focused = state.focused == FocusTarget::RowReveal(index);
            let (bg, border, text_color) = if hovered {
                (
                    COLOR_SECONDARY_HOVER,
                    COLOR_SECONDARY_BORDER,
                    COLOR_TEXT_PRIMARY,
                )
            } else {
                (
                    COLOR_SECONDARY_NORMAL,
                    COLOR_SECONDARY_BORDER,
                    COLOR_TEXT_SECONDARY,
                )
            };
            if focused {
                let halo_pad = scale(2, dpi).max(2);
                let halo_width = scale(2, dpi).max(2);
                draw_rounded_box(
                    hdc,
                    rect(
                        pill_rect.left - halo_pad,
                        pill_rect.top - halo_pad,
                        pill_rect.right + halo_pad,
                        pill_rect.bottom + halo_pad,
                    ),
                    pill_radius + scale(2, dpi),
                    COLOR_BG,
                    COLOR_FOCUS_RING,
                    halo_width,
                );
            }
            draw_rounded_box(hdc, pill_rect, pill_radius, bg, border, line_h);
            draw_text_centered(
                hdc,
                fonts.notice.0,
                if revealed { "Hide" } else { "Show" },
                pill_rect,
                text_color,
            );
        }
        if let Some(divider_y) = row_layout.divider_y {
            fill_solid(
                hdc,
                rect(
                    margin,
                    divider_y,
                    layout.client_width - margin,
                    divider_y + line_h,
                ),
                COLOR_DIVIDER,
            );
        }
    }
}

fn draw_duration_section(
    hdc: HDC,
    spec: &ApprovalDialogSpec,
    state: &DialogUiState,
    layout: &WindowLayout,
    fonts: &WindowFonts,
) {
    let (Some(divider_y), Some(label_rect)) =
        (layout.duration_divider_y, layout.duration_label_rect)
    else {
        return;
    };
    if layout.duration_pills.is_empty() {
        return;
    }
    let dpi = layout.dpi;
    let line_h = scale(1, dpi).max(1);
    let margin = layout.headline_rect.left;
    let palette = mode_palette(spec.mode);
    let enabled = state.is_duration_selector_enabled();

    fill_solid(
        hdc,
        rect(
            margin,
            divider_y,
            layout.client_width - margin,
            divider_y + line_h,
        ),
        COLOR_DIVIDER,
    );
    draw_text_single_left(hdc, fonts.label.0, "Remember", label_rect, COLOR_TEXT_MUTED);

    let radius = scale(4, dpi).max(2);
    let group_focused = enabled && state.focused == FocusTarget::DurationSelector;
    for pill in &layout.duration_pills {
        let selected = state.selected_duration == pill.duration;
        let hovered = enabled && state.hovered_duration == Some(pill.duration);
        let (bg, border, text_color) = if !enabled {
            (
                COLOR_DISABLED_BG,
                COLOR_DISABLED_BORDER,
                COLOR_DISABLED_TEXT,
            )
        } else if selected {
            let fill = if hovered {
                palette.primary_hover
            } else {
                palette.primary_normal
            };
            (fill, palette.primary_hover, COLOR_TEXT_PRIMARY)
        } else if hovered {
            (
                COLOR_SECONDARY_HOVER,
                COLOR_SECONDARY_BORDER,
                COLOR_TEXT_PRIMARY,
            )
        } else {
            (
                COLOR_SECONDARY_NORMAL,
                COLOR_SECONDARY_BORDER,
                COLOR_TEXT_SECONDARY,
            )
        };
        if group_focused && selected {
            let halo_pad = scale(2, dpi).max(2);
            let halo_width = scale(2, dpi).max(2);
            draw_rounded_box(
                hdc,
                rect(
                    pill.rect.left - halo_pad,
                    pill.rect.top - halo_pad,
                    pill.rect.right + halo_pad,
                    pill.rect.bottom + halo_pad,
                ),
                radius + scale(2, dpi),
                COLOR_BG,
                COLOR_FOCUS_RING,
                halo_width,
            );
        }
        draw_rounded_box(hdc, pill.rect, radius, bg, border, line_h);
        draw_text_centered(hdc, fonts.button.0, &pill.label, pill.rect, text_color);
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
    let stripe_w = scale(3, dpi).max(3);
    fill_solid(hdc, box_rect, tone.bg);
    fill_solid(
        hdc,
        rect(
            box_rect.left,
            box_rect.top,
            box_rect.left + stripe_w,
            box_rect.bottom,
        ),
        tone.accent,
    );
    draw_text_wrapped(hdc, fonts.subtitle.0, &banner.text, txt_rect, tone.text);
}

fn draw_supply_section(
    hdc: HDC,
    spec: &ApprovalDialogSpec,
    state: &DialogUiState,
    layout: &WindowLayout,
    fonts: &WindowFonts,
) {
    let (Some(divider_y), Some(title_rect), Some(edit_rect)) = (
        layout.supply_divider_y,
        layout.supply_title_rect,
        layout.supply_edit_rect,
    ) else {
        return;
    };
    let dpi = layout.dpi;
    let line_h = scale(1, dpi).max(1);
    let margin = layout.headline_rect.left;
    fill_solid(
        hdc,
        rect(
            margin,
            divider_y,
            layout.client_width - margin,
            divider_y + line_h,
        ),
        COLOR_DIVIDER,
    );
    draw_text_single_left(
        hdc,
        fonts.value_bold.0,
        "Manual credential",
        title_rect,
        COLOR_TEXT_PRIMARY,
    );
    if let (Some(hint), Some(hint_rect)) = (&spec.supply_hint, layout.supply_hint_rect) {
        draw_text_wrapped(hdc, fonts.footer.0, hint, hint_rect, COLOR_TEXT_MUTED);
    }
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
        scale(4, dpi).max(2),
        COLOR_INPUT_BG,
        if input_focused {
            COLOR_FOCUS_RING
        } else {
            COLOR_INPUT_BORDER
        },
        if input_focused {
            scale(2, dpi).max(2)
        } else {
            line_h
        },
    );
}

fn draw_footer_bar(
    hdc: HDC,
    spec: &ApprovalDialogSpec,
    state: &DialogUiState,
    layout: &WindowLayout,
    fonts: &WindowFonts,
) {
    let dpi = layout.dpi;
    let line_h = scale(1, dpi).max(1);
    fill_solid(hdc, layout.footer_bar_rect, COLOR_FOOTER_BG);
    fill_solid(
        hdc,
        rect(
            0,
            layout.footer_bar_rect.top,
            layout.client_width,
            layout.footer_bar_rect.top + line_h,
        ),
        COLOR_DIVIDER,
    );
    draw_text_wrapped(
        hdc,
        fonts.footer.0,
        &spec.footer_note,
        layout.footer_note_rect,
        COLOR_TEXT_MUTED,
    );
    for button in &layout.buttons {
        draw_button(hdc, button, spec, state, fonts, dpi);
    }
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
            ApprovalButtonKind::Supply | ApprovalButtonKind::Deny => {
                let bg = if pressed {
                    COLOR_SECONDARY_PRESSED
                } else if hovered {
                    COLOR_SECONDARY_HOVER
                } else {
                    COLOR_SECONDARY_NORMAL
                };
                (bg, COLOR_SECONDARY_BORDER, COLOR_TEXT_PRIMARY)
            }
        }
    } else {
        (
            COLOR_DISABLED_BG,
            COLOR_DISABLED_BORDER,
            COLOR_DISABLED_TEXT,
        )
    };

    let radius = scale(4, dpi).max(2);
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
            COLOR_FOOTER_BG,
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
    let arming_secs = state.button_arming_seconds(button.kind);
    let display_label = if matches!(
        button.kind,
        ApprovalButtonKind::Approve | ApprovalButtonKind::Deny
    ) && arming_secs > 0
    {
        format!("{} ({arming_secs}s)", button.label)
    } else {
        button.label.clone()
    };
    draw_text_centered(hdc, fonts.button.0, &display_label, text_rect, text_color);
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

fn measure_single_line_width(hdc: HDC, font: HFONT, text: &str) -> i32 {
    let wide = identity::wide(text);
    // SAFETY: selects our owned font into our owned DC.
    let old_font = unsafe { SelectObject(hdc, font) };
    let mut bounds = RECT::default();
    let len = i32::try_from(wide.len().saturating_sub(1)).unwrap_or(0);
    // SAFETY: `wide` is live UTF-16 and `bounds` is writable; `DT_CALCRECT` measures without drawing.
    let _ = unsafe {
        DrawTextW(
            hdc,
            wide.as_ptr(),
            len,
            &raw mut bounds,
            DT_SINGLELINE | DT_CALCRECT | DT_NOPREFIX,
        )
    };
    // SAFETY: restores the DC's prior font.
    unsafe { SelectObject(hdc, old_font) };
    (bounds.right - bounds.left).max(0)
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

fn draw_text_single_right(hdc: HDC, font: HFONT, text: &str, mut area: RECT, color: u32) {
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
            DT_RIGHT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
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
    use crate::broker::preferences::ApprovalCooldowns;
    use crate::platform::approval_dialog_model::ApprovalDialogMode;
    use crate::platform::approval_dialog_model::ApprovalMetadataRow;
    use crate::platform::approval_dialog_model::TOTAL_TIMEOUT_US;
    use crate::platform::approval_window_layout::LOGICAL_WIDTH;
    use crate::platform::native_approval::build_preview_spec;
    use std::path::Path;

    #[test]
    fn cooldown_changes_pixels_inside_each_button() {
        let spec = build_preview_spec(4242).with_cooldowns(ApprovalCooldowns::default());
        let mut state = DialogUiState::new(&spec, false);
        let layout = WindowLayout::compute(&spec, &state, 96, &WindowFonts::for_dpi(96));
        let cooling = render_offscreen_bmp(&spec, &state, 96);
        state.update_visible_elapsed_us(3_000_000);
        let armed = render_offscreen_bmp(&spec, &state, 96);
        assert_eq!(cooling.len(), armed.len());
        for kind in [ApprovalButtonKind::Approve, ApprovalButtonKind::Deny] {
            let rect = layout
                .buttons
                .iter()
                .find(|button| button.kind == kind)
                .unwrap()
                .rect;
            // Top-down BGRA bitmap with a 54-byte header. Compare only visible channels.
            let changed = (rect.top + 2..rect.bottom - 2).any(|y| {
                (rect.left + 2..rect.right - 2).any(|x| {
                    let offset = 54 + usize::try_from((y * layout.client_width + x) * 4).unwrap();
                    cooling[offset..offset + 3] != armed[offset..offset + 3]
                })
            });
            assert!(changed, "{kind:?} did not change when armed");
        }
    }

    #[test]
    fn offscreen_paint_renders_subpixel_progress_edge_and_content() {
        let spec = ApprovalDialogSpec {
            mode: ApprovalDialogMode::Credential,
            window_title: "teamy-broker item approval".into(),
            mode_notice: None,
            headline: "Allow teamy-tts to read this secret?".into(),
            subtitle: "15-minute lease from approval. Does not renew on use.".into(),
            rows: vec![ApprovalMetadataRow {
                label: "Secret".into(),
                value: "op://YourVault/YourItem/credential".into(),
                masked_value: None,
                monospace: true,
                emphasize: true,
            }],
            initial_banner: None,
            approve_label: "Use desktop 1Password".into(),
            deny_label: "Deny".into(),
            supply_label: "Send credential".into(),
            supply_hint: None,
            footer_note: "Closing, Esc, or timeout denies.".into(),
            show_supply_section: false,
            cooldowns: ApprovalCooldowns::default(),
            duration_options: Vec::new(),
        };
        let mut state = DialogUiState::new(&spec, false);
        // Set half a pixel past mid-width so the progress edge column is sub-pixel blended.
        state.remaining_us = TOTAL_TIMEOUT_US / 2 - 40_540;
        let bmp = render_offscreen_bmp(&spec, &state, 96);
        assert_eq!(&bmp[..2], b"BM");
        assert!(bmp.len() > 54);
        let pixels = &bmp[54..];
        let (full_px, edge_alpha) = state.progress_subpixel(LOGICAL_WIDTH);
        assert!(edge_alpha > 0);
        let full_idx = usize::try_from((full_px - 1) * 4).unwrap();
        let edge_idx = usize::try_from(full_px * 4).unwrap();
        let track_idx = usize::try_from((full_px + 1) * 4).unwrap();
        assert_ne!(
            &pixels[edge_idx..edge_idx + 3],
            &pixels[full_idx..full_idx + 3]
        );
        assert_ne!(
            &pixels[edge_idx..edge_idx + 3],
            &pixels[track_idx..track_idx + 3]
        );
    }

    #[test]
    fn switching_duration_pill_updates_subtitle_and_pill_pixels() {
        use crate::broker::grants::ApprovalDuration;
        use crate::platform::native_approval::build_credential_spec;
        use crate::protocol::AcquireRequest;
        use crate::protocol::Backend;

        let request = AcquireRequest {
            account: "synthetic-account".into(),
            secret_ref: "op://Synthetic/Service/credential".into(),
            purpose: "verify duration pill repaint".into(),
            requesting_app: "synthetic-app".into(),
            destination: "https://api.example.invalid".into(),
            backend: Backend::Memory,
        };
        let spec = build_credential_spec(&request, 4242, false, false, false);
        let mut state = DialogUiState::new(&spec, false);
        let layout = WindowLayout::compute(&spec, &state, 96, &WindowFonts::for_dpi(96));
        let before = render_offscreen_bmp(&spec, &state, 96);
        assert!(state.select_duration(ApprovalDuration::FourHours));
        let after = render_offscreen_bmp(&spec, &state, 96);
        assert_eq!(before.len(), after.len());

        let region_changed = |area: RECT| {
            (area.top + 1..area.bottom - 1).any(|y| {
                (area.left + 1..area.right - 1).any(|x| {
                    let offset = 54 + usize::try_from((y * layout.client_width + x) * 4).unwrap();
                    before[offset..offset + 3] != after[offset..offset + 3]
                })
            })
        };
        assert!(region_changed(layout.subtitle_rect));
        let four_hour_pill = layout
            .duration_pills
            .iter()
            .find(|pill| pill.duration == ApprovalDuration::FourHours)
            .unwrap()
            .rect;
        assert!(region_changed(four_hour_pill));

        // Toggling Account Show <-> Hide changes pixels in both the Account value and its pill.
        let account_idx = spec
            .rows
            .iter()
            .position(|row| row.label == "Account")
            .expect("account row expected");
        let masked_bmp = render_offscreen_bmp(&spec, &state, 96);
        assert!(state.toggle_row_reveal(account_idx));
        let revealed_bmp = render_offscreen_bmp(&spec, &state, 96);
        let account_layout = &layout.rows[account_idx];
        let account_pill = account_layout.reveal_rect.expect("Show/Hide pill expected");
        let diff_between = |a: &[u8], b: &[u8], area: RECT| {
            (area.top + 1..area.bottom - 1).any(|y| {
                (area.left + 1..area.right - 1).any(|x| {
                    let offset = 54 + usize::try_from((y * layout.client_width + x) * 4).unwrap();
                    a[offset..offset + 3] != b[offset..offset + 3]
                })
            })
        };
        assert!(diff_between(
            &masked_bmp,
            &revealed_bmp,
            account_layout.value_rect
        ));
        assert!(diff_between(&masked_bmp, &revealed_bmp, account_pill));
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

        // 1. Live credential approval (100% DPI, armed, Deny focused, Approve hovered, 44s remaining)
        let live_spec = build_credential_spec(&request, 14820, false, false, false);
        let mut live_state = DialogUiState::new(&live_spec, false);
        live_state.remaining_us = 44_000_000;
        live_state.update_visible_elapsed_us(3_000_000);
        live_state.hovered = Some(ApprovalButtonKind::Approve);
        fs::write(
            out_dir.join("01-credential-100dpi.bmp"),
            render_offscreen_bmp(&live_spec, &live_state, 96),
        )
        .unwrap();

        // 2. Fixture + manual supply + warning countdown (100% DPI, armed, 12s remaining)
        let fixture_spec = build_credential_spec(&request, 14820, true, true, true);
        let mut fixture_state = DialogUiState::new(&fixture_spec, true);
        fixture_state.remaining_us = 12_000_000;
        fixture_state.update_visible_elapsed_us(3_000_000);
        fs::write(
            out_dir.join("02-fixture-supply-100dpi.bmp"),
            render_offscreen_bmp(&fixture_spec, &fixture_state, 96),
        )
        .unwrap();

        // 3. Resident preview dummy (150% DPI, armed, 55s remaining)
        let preview_spec = build_preview_spec(2048);
        let mut preview_state = DialogUiState::new(&preview_spec, false);
        preview_state.remaining_us = 55_000_000;
        preview_state.update_visible_elapsed_us(3_000_000);
        fs::write(
            out_dir.join("03-preview-150dpi.bmp"),
            render_offscreen_bmp(&preview_spec, &preview_state, 144),
        )
        .unwrap();

        // 4. Live credential approval during default 3s approve / 1s deny cooldowns (100% DPI)
        let mut arming_state = DialogUiState::new(&live_spec, false);
        arming_state.remaining_us = 59_500_000;
        arming_state.update_visible_elapsed_us(400_000);
        fs::write(
            out_dir.join("04-credential-arming-100dpi.bmp"),
            render_offscreen_bmp(&live_spec, &arming_state, 96),
        )
        .unwrap();

        dump_apk_signing_snapshot(&out_dir);
    }

    fn dump_apk_signing_snapshot(out_dir: &Path) {
        use crate::broker::op_display_names::OpDisplayNames;
        use crate::broker::preferences::UserPreferences;
        use crate::broker::signing_profile::SigningProfile;
        use crate::platform::caller_process_node::CallerProcessNode;
        use crate::platform::caller_process_tree::CallerProcessTree;
        use crate::platform::native_approval::build_signing_spec_with_context;
        use crate::protocol::SensitivityTier;
        use crate::protocol::SignArtifactRequest;
        use std::fs;

        let caller_tree = CallerProcessTree {
            nodes: vec![
                CallerProcessNode {
                    pid: 4120,
                    name: "explorer.exe".into(),
                },
                CallerProcessNode {
                    pid: 19844,
                    name: "editor.exe".into(),
                },
                CallerProcessNode {
                    pid: 31020,
                    name: "pwsh.exe".into(),
                },
                CallerProcessNode {
                    pid: 42718,
                    name: "teamy-broker.exe".into(),
                },
            ],
        };
        let sign_req = SignArtifactRequest {
            tier: SensitivityTier::AppCodeSigning,
            target_app: "teamy-broker".into(),
            requesting_app: "teamy-broker-cli".into(),
            purpose: "Sign synthetic Android release APK".into(),
            artifact_path:
                r"C:\Build\teamy-broker\android\build\release\teamy-broker-unsigned-aligned.apk"
                    .into(),
            expected_sha256: "0123456789abcdef".repeat(4),
            account: "synthetic-account".into(),
            pfx_secret_ref: "op://Synthetic/Signing/pfx_base64".into(),
            passphrase_secret_ref: "op://Synthetic/Signing/pfx_passphrase".into(),
            timestamp_url: None,
            apk_output_path: Some(
                r"C:\Build\teamy-broker\android\build\release\teamy-broker-release.apk".into(),
            ),
            apk_signing_alias: Some("synthetic-release".into()),
            apk_expected_signer_sha256: Some("fedcba9876543210".repeat(4)),
        };
        let profile = SigningProfile {
            android_signing_keystore_ref: Some(sign_req.pfx_secret_ref.clone()),
            android_signing_label: Some("Synthetic / Android Release Signing".into()),
            ..SigningProfile::default()
        };
        let sign_spec = build_signing_spec_with_context(
            &sign_req,
            42718,
            &caller_tree,
            Some(&profile),
            &OpDisplayNames::default(),
        )
        .with_tier_preferences(UserPreferences::default());
        let mut sign_state = DialogUiState::new(&sign_spec, false);
        sign_state.sync_timeout(82_000_000, true);
        sign_state.update_visible_elapsed_us(3_000_000);
        sign_state.extend_timeout = ExtendTimeoutButtonState::Hovered;
        fs::write(
            out_dir.join("05-apk-signing-extended-100dpi.bmp"),
            render_offscreen_bmp(&sign_spec, &sign_state, 96),
        )
        .unwrap();
    }
}
