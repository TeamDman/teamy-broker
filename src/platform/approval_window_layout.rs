use super::approval_dialog_model::ApprovalButtonKind;
use super::approval_dialog_model::ApprovalDialogSpec;
use super::approval_dialog_model::DialogUiState;
use super::approval_dialog_model::EXTEND_TIMEOUT_LABEL;
use super::approval_window_theme::OwnedMemDc;
use super::approval_window_theme::WindowFonts;
use super::approval_window_theme::scale;
use super::duration_pill_layout::DurationPillLayout;
use super::identity;
use crate::broker::grants::ApprovalDuration;
use std::ptr;
use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::Gdi::CreateCompatibleDC;
use windows_sys::Win32::Graphics::Gdi::DT_CALCRECT;
use windows_sys::Win32::Graphics::Gdi::DT_EDITCONTROL;
use windows_sys::Win32::Graphics::Gdi::DT_LEFT;
use windows_sys::Win32::Graphics::Gdi::DT_NOPREFIX;
use windows_sys::Win32::Graphics::Gdi::DT_SINGLELINE;
use windows_sys::Win32::Graphics::Gdi::DT_WORDBREAK;
use windows_sys::Win32::Graphics::Gdi::DrawTextW;
use windows_sys::Win32::Graphics::Gdi::HDC;
use windows_sys::Win32::Graphics::Gdi::HFONT;
use windows_sys::Win32::Graphics::Gdi::SelectObject;

pub(crate) const LOGICAL_WIDTH: i32 = 740;
const LOGICAL_MARGIN: i32 = 24;
const LOGICAL_LABEL_COL: i32 = 96;

#[derive(Clone)]
pub(crate) struct RowLayout {
    pub label_rect: RECT,
    pub value_rect: RECT,
    pub reveal_rect: Option<RECT>,
    pub divider_y: Option<i32>,
}

#[derive(Clone)]
pub(crate) struct ButtonLayout {
    pub kind: ApprovalButtonKind,
    pub rect: RECT,
    pub label: String,
}

struct HeaderMetrics {
    progress_track: RECT,
    mode_notice: Option<RECT>,
    countdown: RECT,
    extend_timeout: RECT,
    headline: RECT,
    subtitle: RECT,
    timing: RECT,
    bottom_divider_y: i32,
}

struct SupplyMetrics {
    top_divider_y: i32,
    title: RECT,
    hint: Option<RECT>,
    edit: RECT,
}

struct DurationMetrics {
    top_divider_y: i32,
    label: RECT,
    pills: Vec<DurationPillLayout>,
}

#[derive(Clone)]
pub(crate) struct WindowLayout {
    pub dpi: u32,
    pub client_width: i32,
    pub client_height: i32,
    pub progress_track_rect: RECT,
    pub mode_notice_rect: Option<RECT>,
    pub countdown_rect: RECT,
    pub extend_timeout_rect: RECT,
    pub headline_rect: RECT,
    pub subtitle_rect: RECT,
    pub timing_rect: RECT,
    pub header_divider_y: i32,
    pub rows: Vec<RowLayout>,
    pub duration_divider_y: Option<i32>,
    pub duration_label_rect: Option<RECT>,
    pub duration_pills: Vec<DurationPillLayout>,
    pub banner_rect: Option<RECT>,
    pub banner_text_rect: Option<RECT>,
    pub supply_divider_y: Option<i32>,
    pub supply_title_rect: Option<RECT>,
    pub supply_hint_rect: Option<RECT>,
    pub supply_edit_rect: Option<RECT>,
    pub footer_bar_rect: RECT,
    pub footer_note_rect: RECT,
    pub buttons: Vec<ButtonLayout>,
}

impl WindowLayout {
    /// Compute all DPI-scaled layout rectangles using exact Win32 text measurement.
    #[must_use]
    pub fn compute(
        spec: &ApprovalDialogSpec,
        state: &DialogUiState,
        dpi: u32,
        fonts: &WindowFonts,
    ) -> Self {
        // SAFETY: creates a screen-compatible memory DC solely for `DrawTextW(DT_CALCRECT)`.
        let mem_dc = OwnedMemDc(unsafe { CreateCompatibleDC(ptr::null_mut()) });
        Self::compute_with_dc(spec, state, dpi, fonts, mem_dc.0)
    }

    #[must_use]
    pub fn compute_with_dc(
        spec: &ApprovalDialogSpec,
        state: &DialogUiState,
        dpi: u32,
        fonts: &WindowFonts,
        hdc: HDC,
    ) -> Self {
        let width = scale(LOGICAL_WIDTH, dpi);
        let margin = scale(LOGICAL_MARGIN, dpi);
        let content_w = width - margin * 2;

        let header = layout_header(hdc, spec, fonts, dpi, width, margin, content_w);
        let (rows, mut y) = layout_rows(
            hdc,
            spec,
            state,
            fonts,
            dpi,
            width,
            margin,
            header.bottom_divider_y,
        );

        let duration = layout_duration_selector(hdc, spec, fonts, dpi, width, margin, &mut y);
        let (banner_rect, banner_text_rect) =
            layout_banner(hdc, state, fonts, dpi, width, margin, &mut y);
        let supply = layout_supply(hdc, spec, fonts, dpi, width, margin, content_w, &mut y);

        let footer_top = y + scale(16, dpi);
        let note_top = footer_top + scale(13, dpi);
        let note_h = measure_wrapped_height(hdc, fonts.footer.0, &spec.footer_note, content_w);
        let footer_note_rect = rect(margin, note_top, width - margin, note_top + note_h);

        let button_top = footer_note_rect.bottom + scale(12, dpi);
        let (buttons, button_bottom) =
            layout_buttons(hdc, spec, fonts, dpi, width, margin, content_w, button_top);
        let client_height = button_bottom + scale(16, dpi);
        let footer_bar_rect = rect(0, footer_top, width, client_height);

        let (duration_divider_y, duration_label_rect, duration_pills) = match duration {
            Some(metrics) => (
                Some(metrics.top_divider_y),
                Some(metrics.label),
                metrics.pills,
            ),
            None => (None, None, Vec::new()),
        };

        Self {
            dpi,
            client_width: width,
            client_height,
            progress_track_rect: header.progress_track,
            mode_notice_rect: header.mode_notice,
            countdown_rect: header.countdown,
            extend_timeout_rect: header.extend_timeout,
            headline_rect: header.headline,
            subtitle_rect: header.subtitle,
            timing_rect: header.timing,
            header_divider_y: header.bottom_divider_y,
            rows,
            duration_divider_y,
            duration_label_rect,
            duration_pills,
            banner_rect,
            banner_text_rect,
            supply_divider_y: supply.as_ref().map(|item| item.top_divider_y),
            supply_title_rect: supply.as_ref().map(|item| item.title),
            supply_hint_rect: supply.as_ref().and_then(|item| item.hint),
            supply_edit_rect: supply.as_ref().map(|item| item.edit),
            footer_bar_rect,
            footer_note_rect,
            buttons,
        }
    }

    #[must_use]
    pub fn hit_test_button(&self, x: i32, y: i32) -> Option<ApprovalButtonKind> {
        self.buttons
            .iter()
            .find(|button| point_in_rect(x, y, button.rect))
            .map(|button| button.kind)
    }

    #[must_use]
    pub fn hit_test_duration_pill(&self, x: i32, y: i32) -> Option<ApprovalDuration> {
        self.duration_pills
            .iter()
            .find(|pill| point_in_rect(x, y, pill.rect))
            .map(|pill| pill.duration)
    }

    #[must_use]
    pub fn hit_test_row_reveal(&self, x: i32, y: i32) -> Option<usize> {
        self.rows.iter().enumerate().find_map(|(index, row)| {
            row.reveal_rect
                .filter(|area| point_in_rect(x, y, *area))
                .map(|_| index)
        })
    }

    #[must_use]
    pub const fn hit_test_extend_timeout(&self, x: i32, y: i32) -> bool {
        point_in_rect(x, y, self.extend_timeout_rect)
    }
}

fn layout_header(
    hdc: HDC,
    spec: &ApprovalDialogSpec,
    fonts: &WindowFonts,
    dpi: u32,
    width: i32,
    margin: i32,
    content_w: i32,
) -> HeaderMetrics {
    let progress_h = scale(3, dpi).max(3);
    let progress_track = rect(0, 0, width, progress_h);
    let mut y = progress_track.bottom + scale(18, dpi);

    let extend_pad_x = scale(9, dpi);
    let extend_gap = scale(8, dpi);
    let extend_h = scale(22, dpi);
    let extend_text_w = measure_single_line(hdc, fonts.notice.0, EXTEND_TIMEOUT_LABEL).0;
    let extend_w = (extend_text_w + extend_pad_x * 2).max(scale(44, dpi));

    let countdown_text = measure_single_line(hdc, fonts.countdown.0, "300s left");
    let countdown_w = (countdown_text.0 + scale(4, dpi)).max(scale(74, dpi));
    let countdown_h = countdown_text.1;
    let timer_cluster_w = countdown_w + extend_gap + extend_w;

    let mode_notice = spec.mode_notice.as_ref().map(|notice| {
        let size = measure_single_line(hdc, fonts.notice.0, notice);
        let tag_h = (size.1 + scale(6, dpi)).max(extend_h);
        let tag_w = (size.0 + scale(16, dpi)).min(content_w - timer_cluster_w - scale(12, dpi));
        let box_rect = rect(margin, y, margin + tag_w, y + tag_h);
        y = box_rect.bottom + scale(10, dpi);
        box_rect
    });

    let headline_max_w = if mode_notice.is_some() {
        content_w
    } else {
        (content_w - timer_cluster_w - scale(12, dpi)).max(scale(240, dpi))
    };
    let headline_h = measure_wrapped_height(hdc, fonts.headline.0, &spec.headline, headline_max_w);
    let headline = rect(margin, y, margin + headline_max_w, y + headline_h);

    let extend_y = mode_notice.map_or_else(
        || {
            let line_h = measure_single_line(hdc, fonts.headline.0, "Ag").1;
            (headline.top + (line_h - extend_h) / 2).max(progress_track.bottom + scale(8, dpi))
        },
        |notice_rect| notice_rect.top + (notice_rect.bottom - notice_rect.top - extend_h) / 2,
    );
    let extend_timeout = rect(
        width - margin - extend_w,
        extend_y,
        width - margin,
        extend_y + extend_h,
    );
    let countdown_y = extend_timeout.top + (extend_h - countdown_h) / 2;
    let countdown = rect(
        extend_timeout.left - extend_gap - countdown_w,
        countdown_y,
        extend_timeout.left - extend_gap,
        countdown_y + countdown_h,
    );

    y = headline.bottom + scale(6, dpi);
    // Reserve the tallest dynamic subtitle across all offered durations so switching pills never shifts buttons.
    let mut subtitle_h = measure_wrapped_height(hdc, fonts.subtitle.0, &spec.subtitle, content_w);
    let tier = spec.mode.sensitivity_tier();
    for option in &spec.duration_options {
        subtitle_h = subtitle_h.max(measure_wrapped_height(
            hdc,
            fonts.subtitle.0,
            option.subtitle_for_tier(tier),
            content_w,
        ));
    }
    let subtitle = rect(margin, y, width - margin, y + subtitle_h);
    let timing_top = subtitle.bottom + scale(5, dpi);
    let timing_h = measure_single_line(
        hdc,
        fonts.footer.0,
        "Started 00:00:00 \u{00b7} 300s ago \u{00b7} +240s added (8\u{00d7} +30s)",
    )
    .1;
    let timing = rect(margin, timing_top, width - margin, timing_top + timing_h);
    let bottom_divider_y = timing.bottom + scale(14, dpi);

    HeaderMetrics {
        progress_track,
        mode_notice,
        countdown,
        extend_timeout,
        headline,
        subtitle,
        timing,
        bottom_divider_y,
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "Internal layout helper threads measurement DC, dialog spec, UI reveal state, fonts, and DPI geometry"
)]
fn layout_rows(
    hdc: HDC,
    spec: &ApprovalDialogSpec,
    state: &DialogUiState,
    fonts: &WindowFonts,
    dpi: u32,
    width: i32,
    margin: i32,
    top_divider_y: i32,
) -> (Vec<RowLayout>, i32) {
    let label_col_w = scale(LOGICAL_LABEL_COL, dpi);
    let value_left = margin + label_col_w + scale(16, dpi);
    let value_right = width - margin;
    let base_value_w = (value_right - value_left).max(scale(180, dpi));

    let reveal_pad_x = scale(9, dpi);
    let reveal_gap = scale(8, dpi);
    let reveal_h = scale(22, dpi);
    let show_w = measure_single_line(hdc, fonts.notice.0, "Show").0;
    let hide_w = measure_single_line(hdc, fonts.notice.0, "Hide").0;
    let reveal_w = (show_w.max(hide_w) + reveal_pad_x * 2).max(scale(46, dpi));

    let mut y = top_divider_y + scale(14, dpi);
    let mut rows = Vec::with_capacity(spec.rows.len());
    let row_gap = scale(9, dpi);
    let label_baseline_nudge = scale(1, dpi);
    for (index, row) in spec.rows.iter().enumerate() {
        let revealed = state.is_row_revealed(index);
        let displayed_text = row.display_text(revealed);
        let font = if row.is_revealable() && !revealed {
            if row.emphasize {
                fonts.value_bold.0
            } else {
                fonts.value.0
            }
        } else if row.monospace {
            fonts.mono.0
        } else if row.emphasize {
            fonts.value_bold.0
        } else {
            fonts.value.0
        };
        let label_h = measure_single_line(hdc, fonts.label.0, &row.label).1;
        let (text_right, reveal_rect) = if row.is_revealable() {
            let pill_left = (value_right - reveal_w).max(value_left + scale(120, dpi));
            let text_right = (pill_left - reveal_gap).max(value_left + scale(100, dpi));
            (
                text_right,
                Some(rect(pill_left, y, value_right, y + reveal_h)),
            )
        } else {
            (value_right, None)
        };
        let value_w = (text_right - value_left)
            .min(base_value_w)
            .max(scale(100, dpi));
        let value_h = measure_wrapped_height(hdc, font, displayed_text, value_w);
        let row_h = value_h
            .max(label_h + label_baseline_nudge)
            .max(if reveal_rect.is_some() { reveal_h } else { 0 });

        let label_rect = rect(
            margin,
            y + label_baseline_nudge,
            margin + label_col_w,
            y + label_baseline_nudge + label_h,
        );
        let value_rect = rect(value_left, y, text_right, y + value_h);
        y += row_h;
        let divider_y = (index + 1 < spec.rows.len()).then(|| {
            let div = y + row_gap;
            y += row_gap * 2;
            div
        });
        rows.push(RowLayout {
            label_rect,
            value_rect,
            reveal_rect,
            divider_y,
        });
    }
    (rows, y)
}

fn layout_duration_selector(
    hdc: HDC,
    spec: &ApprovalDialogSpec,
    fonts: &WindowFonts,
    dpi: u32,
    width: i32,
    margin: i32,
    y: &mut i32,
) -> Option<DurationMetrics> {
    if !spec.show_duration_selector() {
        return None;
    }
    let top_divider_y = *y + scale(12, dpi);
    let row_top = top_divider_y + scale(12, dpi);
    let label_col_w = scale(LOGICAL_LABEL_COL, dpi);
    let pills_left = margin + label_col_w + scale(16, dpi);
    let pills_right = width - margin;
    let available_w = (pills_right - pills_left).max(scale(180, dpi));

    let pill_h = scale(28, dpi);
    let pill_pad_x = scale(11, dpi);
    let pill_min_w = scale(38, dpi);
    let pill_gap = scale(6, dpi);

    let tier = spec.mode.sensitivity_tier();
    let mut widths: Vec<i32> = spec
        .duration_options
        .iter()
        .map(|duration| {
            (measure_single_line(hdc, fonts.button.0, duration.pill_label_for_tier(tier)).0
                + pill_pad_x * 2)
                .max(pill_min_w)
        })
        .collect();
    let total_gaps =
        pill_gap * i32::try_from(spec.duration_options.len().saturating_sub(1)).unwrap_or(0);
    let total_w: i32 = widths.iter().sum::<i32>() + total_gaps;
    if total_w > available_w && !widths.is_empty() {
        let count = i32::try_from(widths.len()).unwrap_or(1);
        let max_each = ((available_w - total_gaps) / count).max(scale(32, dpi));
        for slot in &mut widths {
            *slot = (*slot).min(max_each);
        }
    }

    let mut cursor_x = pills_left;
    let mut pills = Vec::with_capacity(spec.duration_options.len());
    for (&duration, pill_w) in spec.duration_options.iter().zip(widths) {
        let right = (cursor_x + pill_w).min(pills_right);
        pills.push(DurationPillLayout {
            duration,
            rect: rect(cursor_x, row_top, right, row_top + pill_h),
            label: duration.pill_label_for_tier(tier).to_owned(),
        });
        cursor_x = right + pill_gap;
    }

    let label_h = measure_single_line(hdc, fonts.label.0, "Remember").1;
    let label_top = row_top + (pill_h - label_h).max(0) / 2;
    let label = rect(margin, label_top, margin + label_col_w, label_top + label_h);
    *y = row_top + pill_h;
    Some(DurationMetrics {
        top_divider_y,
        label,
        pills,
    })
}

fn layout_banner(
    hdc: HDC,
    state: &DialogUiState,
    fonts: &WindowFonts,
    dpi: u32,
    width: i32,
    margin: i32,
    y: &mut i32,
) -> (Option<RECT>, Option<RECT>) {
    let Some(banner) = &state.status_banner else {
        return (None, None);
    };
    *y += scale(14, dpi);
    let pad_x = scale(12, dpi);
    let pad_y = scale(9, dpi);
    let stripe_w = scale(3, dpi).max(3);
    let text_left = margin + stripe_w + pad_x;
    let text_right = width - margin - pad_x;
    let text_h = measure_wrapped_height(
        hdc,
        fonts.subtitle.0,
        &banner.text,
        (text_right - text_left).max(scale(160, dpi)),
    );
    let box_rect = rect(margin, *y, width - margin, *y + text_h + pad_y * 2);
    let txt_rect = rect(text_left, *y + pad_y, text_right, *y + pad_y + text_h);
    *y = box_rect.bottom;
    (Some(box_rect), Some(txt_rect))
}

#[expect(
    clippy::too_many_arguments,
    reason = "Internal layout helper threads DPI, margins, fonts and vertical cursor cleanly"
)]
fn layout_supply(
    hdc: HDC,
    spec: &ApprovalDialogSpec,
    fonts: &WindowFonts,
    dpi: u32,
    width: i32,
    margin: i32,
    content_w: i32,
    y: &mut i32,
) -> Option<SupplyMetrics> {
    if !spec.show_supply_section {
        return None;
    }
    let top_divider_y = *y + scale(14, dpi);
    let title_top = top_divider_y + scale(14, dpi);
    let title_h = measure_single_line(hdc, fonts.value_bold.0, "Manual credential").1;
    let title = rect(margin, title_top, width - margin, title_top + title_h);

    let mut cursor = title.bottom;
    let hint = spec.supply_hint.as_ref().map(|text| {
        let top = cursor + scale(4, dpi);
        let h = measure_wrapped_height(hdc, fonts.footer.0, text, content_w);
        cursor = top + h;
        rect(margin, top, width - margin, cursor)
    });

    let edit_top = cursor + scale(8, dpi);
    let edit_h = scale(30, dpi);
    let edit = rect(margin, edit_top, width - margin, edit_top + edit_h);
    *y = edit.bottom;
    Some(SupplyMetrics {
        top_divider_y,
        title,
        hint,
        edit,
    })
}

#[expect(
    clippy::too_many_arguments,
    reason = "Internal layout helper computes button widths and right-aligned placement"
)]
fn layout_buttons(
    hdc: HDC,
    spec: &ApprovalDialogSpec,
    fonts: &WindowFonts,
    dpi: u32,
    width: i32,
    margin: i32,
    content_w: i32,
    y: i32,
) -> (Vec<ButtonLayout>, i32) {
    let button_h = scale(34, dpi);
    let button_pad_x = scale(16, dpi);
    let button_min_w = scale(84, dpi);
    let button_gap = scale(10, dpi);

    let mut specs = vec![(ApprovalButtonKind::Approve, spec.approve_label.clone())];
    if spec.show_supply_section {
        specs.push((ApprovalButtonKind::Supply, spec.supply_label.clone()));
    }
    specs.push((ApprovalButtonKind::Deny, spec.deny_label.clone()));

    let mut widths: Vec<i32> = specs
        .iter()
        .map(|(kind, label)| {
            // Reserve space for the `(Ns)` cooldown suffix so buttons never shift when armed.
            let max_cooldown_secs = match kind {
                ApprovalButtonKind::Approve => spec.cooldowns.approve_seconds(),
                ApprovalButtonKind::Deny => spec.cooldowns.deny_seconds(),
                ApprovalButtonKind::Supply => 0,
            };
            let measured_text = if max_cooldown_secs >= 10 {
                format!("{label} (88s)")
            } else if max_cooldown_secs > 0 {
                format!("{label} ({max_cooldown_secs}s)")
            } else {
                label.clone()
            };
            (measure_single_line(hdc, fonts.button.0, &measured_text).0 + button_pad_x * 2)
                .max(button_min_w)
        })
        .collect();

    let total_gaps = button_gap * i32::try_from(specs.len().saturating_sub(1)).unwrap_or(0);
    let total_w: i32 = widths.iter().sum::<i32>() + total_gaps;
    if total_w > content_w && !widths.is_empty() {
        let count = i32::try_from(widths.len()).unwrap_or(1);
        let max_each = ((content_w - total_gaps) / count).max(scale(60, dpi));
        for slot in &mut widths {
            *slot = (*slot).min(max_each);
        }
    }

    let mut right = width - margin;
    let mut buttons = Vec::with_capacity(specs.len());
    for ((kind, label), btn_w) in specs.into_iter().zip(widths).rev() {
        let left = right - btn_w;
        buttons.push(ButtonLayout {
            kind,
            rect: rect(left, y, right, y + button_h),
            label,
        });
        right = left - button_gap;
    }
    buttons.reverse();
    (buttons, y + button_h)
}

#[must_use]
pub(crate) const fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
    RECT {
        left,
        top,
        right,
        bottom,
    }
}

#[must_use]
pub(crate) const fn point_in_rect(x: i32, y: i32, area: RECT) -> bool {
    x >= area.left && x < area.right && y >= area.top && y < area.bottom
}

fn measure_single_line(hdc: HDC, font: HFONT, text: &str) -> (i32, i32) {
    if hdc.is_null() {
        return (100, 20);
    }
    let wide = identity::wide(text);
    // SAFETY: selects our owned font into our owned measurement DC.
    let previous = unsafe { SelectObject(hdc, font) };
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
    // SAFETY: restores the DC's prior font object.
    unsafe { SelectObject(hdc, previous) };
    (
        (bounds.right - bounds.left).max(1),
        (bounds.bottom - bounds.top).max(1),
    )
}

fn measure_wrapped_height(hdc: HDC, font: HFONT, text: &str, max_width: i32) -> i32 {
    if hdc.is_null() {
        return 20;
    }
    let wide = identity::wide(text);
    // SAFETY: selects our owned font into our owned measurement DC.
    let previous = unsafe { SelectObject(hdc, font) };
    let mut bounds = rect(0, 0, max_width.max(32), 0);
    let len = i32::try_from(wide.len().saturating_sub(1)).unwrap_or(0);
    // SAFETY: `wide` is live UTF-16 and `bounds` is writable; `DT_CALCRECT` computes wrapped height.
    let _ = unsafe {
        DrawTextW(
            hdc,
            wide.as_ptr(),
            len,
            &raw mut bounds,
            DT_LEFT | DT_WORDBREAK | DT_EDITCONTROL | DT_CALCRECT | DT_NOPREFIX,
        )
    };
    // SAFETY: restores the DC's prior font object.
    unsafe { SelectObject(hdc, previous) };
    (bounds.bottom - bounds.top).max(1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::broker::preferences::ApprovalCooldowns;
    use crate::platform::approval_dialog_model::ApprovalDialogMode;
    use crate::platform::approval_dialog_model::ApprovalMetadataRow;
    use crate::platform::approval_dialog_model::ApprovalStatusBanner;
    use crate::platform::approval_dialog_model::BannerTone;

    fn full_spec(show_supply_section: bool) -> ApprovalDialogSpec {
        ApprovalDialogSpec {
            mode: ApprovalDialogMode::SyntheticFixture,
            window_title: "teamy-broker item approval".into(),
            mode_notice: Some("Test fixture — no vault read".into()),
            headline: "Approve synthetic fixture?".into(),
            subtitle: "No 1Password call or vault read occurs.".into(),
            rows: vec![
                ApprovalMetadataRow {
                    label: "App".into(),
                    value: "teamy-tts (PID 4242)".into(),
                    masked_value: None,
                    monospace: false,
                    emphasize: true,
                },
                ApprovalMetadataRow {
                    label: "Secret".into(),
                    value: "op://YourVault/YourItem/credential".into(),
                    masked_value: None,
                    monospace: true,
                    emphasize: true,
                },
                ApprovalMetadataRow {
                    label: "Destination".into(),
                    value: "https://api.example.invalid/v1/text-to-speech/very-long-unbroken-segment-for-wrapping-check".into(),
                    masked_value: None,
                    monospace: true,
                    emphasize: false,
                },
                ApprovalMetadataRow {
                    label: "Purpose".into(),
                    value: "Synthesize high-definition narration audio for the local preview studio and verify multi-line layout wrapping cleanly.".into(),
                    masked_value: None,
                    monospace: false,
                    emphasize: false,
                },
            ],
            initial_banner: Some(ApprovalStatusBanner {
                tone: BannerTone::Warning,
                text: "Test fixture only: enter teamy-fixture-input-v1 or use fixture provider.".into(),
            }),
            approve_label: "Use fixture provider".into(),
            deny_label: "Deny".into(),
            supply_label: "Send credential".into(),
            supply_hint: Some("Fixture accepts teamy-fixture-input-v1 only.".into()),
            footer_note: "Esc closes desktop only. Deny cancels both devices.".into(),
            show_supply_section,
            cooldowns: ApprovalCooldowns::default(),
            duration_options: Vec::new(),
        }
    }

    #[test]
    fn duration_selector_pills_layout_cleanly_across_dpi_without_shifting_height() {
        let mut spec = full_spec(false);
        spec.mode = ApprovalDialogMode::Credential;
        spec.mode_notice = None;
        spec.initial_banner = None;
        spec.duration_options = ApprovalDuration::ALL.to_vec();
        spec.subtitle = ApprovalDuration::Once15m.subtitle().into();

        for dpi in [96_u32, 120, 144, 192] {
            let fonts = WindowFonts::for_dpi(dpi);
            let mut state = DialogUiState::new(&spec, false);
            let initial = WindowLayout::compute(&spec, &state, dpi, &fonts);
            assert_eq!(initial.duration_pills.len(), ApprovalDuration::ALL.len());
            let last_row = initial.rows.last().expect("rows expected");
            let divider_y = initial.duration_divider_y.expect("divider expected");
            assert!(last_row.value_rect.bottom < divider_y);
            for pair in initial.duration_pills.windows(2) {
                assert!(pair[0].rect.right < pair[1].rect.left);
                assert_eq!(pair[0].rect.top, pair[1].rect.top);
            }
            for pill in &initial.duration_pills {
                assert!(pill.rect.top > divider_y);
                assert!(pill.rect.bottom < initial.footer_bar_rect.top);
                assert!(pill.rect.left >= 0 && pill.rect.right <= initial.client_width);
                let cx = i32::midpoint(pill.rect.left, pill.rect.right);
                let cy = i32::midpoint(pill.rect.top, pill.rect.bottom);
                assert_eq!(initial.hit_test_duration_pill(cx, cy), Some(pill.duration));
            }
            assert!(state.select_duration(ApprovalDuration::SevenDays));
            let after_switch = WindowLayout::compute(&spec, &state, dpi, &fonts);
            assert_eq!(initial.client_height, after_switch.client_height);
            assert_eq!(
                initial.buttons.last().unwrap().rect.top,
                after_switch.buttons.last().unwrap().rect.top
            );
        }
    }

    #[test]
    fn layout_stacks_monotonically_without_overlap_across_dpi_scales() {
        for dpi in [96_u32, 120, 144, 192] {
            let spec = full_spec(true);
            let state = DialogUiState::new(&spec, true);
            let fonts = WindowFonts::for_dpi(dpi);
            let layout = WindowLayout::compute(&spec, &state, dpi, &fonts);

            assert_eq!(layout.client_width, scale(LOGICAL_WIDTH, dpi));
            assert!(layout.client_height > layout.header_divider_y);
            let last_row = layout.rows.last().expect("rows expected");
            let banner = layout.banner_rect.expect("banner expected");
            assert!(last_row.value_rect.bottom < banner.top);
            let supply_edit = layout.supply_edit_rect.expect("supply expected");
            assert!(banner.bottom < supply_edit.top);
            assert!(supply_edit.bottom < layout.footer_bar_rect.top);
            assert_eq!(layout.buttons.len(), 3);
            for pair in layout.buttons.windows(2) {
                assert!(pair[0].rect.right < pair[1].rect.left);
                assert_eq!(pair[0].rect.top, pair[1].rect.top);
            }
            for button in &layout.buttons {
                assert!(button.rect.top > layout.footer_note_rect.bottom);
                assert!(button.rect.bottom < layout.client_height);
                assert!(button.rect.left >= 0 && button.rect.right <= layout.client_width);
                let center_x = i32::midpoint(button.rect.left, button.rect.right);
                let center_y = i32::midpoint(button.rect.top, button.rect.bottom);
                assert_eq!(
                    layout.hit_test_button(center_x, center_y),
                    Some(button.kind)
                );
            }
        }
    }

    #[test]
    fn button_widths_reserve_space_for_configured_approve_and_deny_cooldowns() {
        use crate::broker::preferences::ApprovalCooldownSeconds;

        let fonts = WindowFonts::for_dpi(96);
        let zero = full_spec(true).with_cooldowns(ApprovalCooldowns {
            approve: ApprovalCooldownSeconds::try_from(0).unwrap(),
            deny: ApprovalCooldownSeconds::try_from(0).unwrap(),
        });
        let defaults = full_spec(true);
        let two_digit = full_spec(true).with_cooldowns(ApprovalCooldowns {
            approve: ApprovalCooldownSeconds::try_from(15).unwrap(),
            deny: ApprovalCooldownSeconds::try_from(10).unwrap(),
        });

        let zero_layout =
            WindowLayout::compute(&zero, &DialogUiState::new(&zero, true), 96, &fonts);
        let default_layout =
            WindowLayout::compute(&defaults, &DialogUiState::new(&defaults, true), 96, &fonts);
        let two_digit_layout = WindowLayout::compute(
            &two_digit,
            &DialogUiState::new(&two_digit, true),
            96,
            &fonts,
        );

        let width_of = |layout: &WindowLayout, kind: ApprovalButtonKind| {
            let button = layout
                .buttons
                .iter()
                .find(|item| item.kind == kind)
                .expect("button expected");
            button.rect.right - button.rect.left
        };

        assert!(
            width_of(&default_layout, ApprovalButtonKind::Approve)
                > width_of(&zero_layout, ApprovalButtonKind::Approve)
        );
        assert!(
            width_of(&two_digit_layout, ApprovalButtonKind::Approve)
                >= width_of(&default_layout, ApprovalButtonKind::Approve)
        );
        assert!(
            width_of(&two_digit_layout, ApprovalButtonKind::Deny)
                >= width_of(&default_layout, ApprovalButtonKind::Deny)
        );
        for layout in [&zero_layout, &default_layout, &two_digit_layout] {
            for pair in layout.buttons.windows(2) {
                assert!(pair[0].rect.right < pair[1].rect.left);
            }
            for button in &layout.buttons {
                assert!(button.rect.left >= 0 && button.rect.right <= layout.client_width);
            }
        }
    }

    #[test]
    fn tier1_and_tier2_signing_dialogs_layout_bounded_pills_without_overlap() {
        use crate::broker::preferences::UserPreferences;
        use crate::platform::native_approval::build_signing_spec;
        use crate::protocol::SensitivityTier;
        use crate::protocol::SignArtifactRequest;

        let prefs = UserPreferences::default();
        for (tier, expected_labels) in [
            (
                SensitivityTier::PrivilegedServiceUpdate,
                vec!["Once", "10m", "30m"],
            ),
            (
                SensitivityTier::AppCodeSigning,
                vec!["Once", "30m", "1h", "4h"],
            ),
        ] {
            let req = SignArtifactRequest {
                account: "synthetic-account".into(),
                pfx_secret_ref: "op://Synthetic/Signing/pfx_base64".into(),
                passphrase_secret_ref: "op://Synthetic/Signing/pfx_passphrase".into(),
                tier,
                artifact_path: r"C:\Temp\synthetic.exe".into(),
                expected_sha256: "A".repeat(64),
                target_app: "teamy-mft-daemon".into(),
                purpose: "Sign synthetic test build".into(),
                requesting_app: "teamy-broker-cli".into(),
                timestamp_url: Some("https://timestamp.example.invalid/rfc3161".into()),
                apk_signing_alias: None,
                apk_expected_signer_sha256: None,
                apk_output_path: None,
            };
            let spec = build_signing_spec(&req, 4242).with_tier_preferences(prefs);
            let state = DialogUiState::new(&spec, false);
            assert_eq!(state.selected_duration, ApprovalDuration::Once15m);
            for dpi in [96_u32, 144, 192] {
                let fonts = WindowFonts::for_dpi(dpi);
                let layout = WindowLayout::compute(&spec, &state, dpi, &fonts);
                let labels: Vec<&str> = layout
                    .duration_pills
                    .iter()
                    .map(|p| p.label.as_str())
                    .collect();
                assert_eq!(labels, expected_labels);
                assert!(layout.mode_notice_rect.is_some());
                for pair in layout.duration_pills.windows(2) {
                    assert!(pair[0].rect.right < pair[1].rect.left);
                }
            }
        }
    }

    #[test]
    fn reveal_pills_and_long_caller_chain_layout_without_overlap() {
        let mut spec = full_spec(false);
        spec.rows = vec![
            ApprovalMetadataRow {
                label: "Caller chain".into(),
                value: "explorer.exe \u{203a} Antigravity.exe \u{203a} pwsh.exe \u{203a} teamy-broker.exe (PID 42718)".into(),
                masked_value: None,
                monospace: false,
                emphasize: false,
            },
            ApprovalMetadataRow {
                label: "Key ref".into(),
                value: "teamy-software / Teamy Service Update Signing (pfx_base64)\nop://Synthetic/ServiceUpdate/pfx_base64".into(),
                masked_value: Some("teamy-software / Teamy Service Update Signing (pfx_base64)".into()),
                monospace: true,
                emphasize: true,
            },
            ApprovalMetadataRow {
                label: "Account".into(),
                value: "synthetic-account-id".into(),
                masked_value: Some("Hidden (1Password account)".into()),
                monospace: true,
                emphasize: false,
            },
        ];

        for dpi in [96_u32, 120, 144, 192] {
            let fonts = WindowFonts::for_dpi(dpi);
            let mut state = DialogUiState::new(&spec, false);
            let collapsed = WindowLayout::compute(&spec, &state, dpi, &fonts);
            assert!(collapsed.rows[0].reveal_rect.is_none());
            for row_idx in [1_usize, 2] {
                let row = &collapsed.rows[row_idx];
                let pill = row.reveal_rect.expect("reveal pill expected");
                assert!(row.value_rect.right < pill.left);
                assert!(pill.right <= collapsed.client_width);
                let cx = i32::midpoint(pill.left, pill.right);
                let cy = i32::midpoint(pill.top, pill.bottom);
                assert_eq!(collapsed.hit_test_row_reveal(cx, cy), Some(row_idx));
            }
            assert!(collapsed.rows[0].value_rect.bottom < collapsed.rows[1].value_rect.top);
            assert!(collapsed.rows[1].value_rect.bottom < collapsed.rows[2].value_rect.top);

            assert!(state.toggle_row_reveal(1));
            let expanded = WindowLayout::compute(&spec, &state, dpi, &fonts);
            assert!(expanded.rows[1].value_rect.bottom > collapsed.rows[1].value_rect.bottom);
            assert!(expanded.rows[1].value_rect.bottom < expanded.rows[2].value_rect.top);
            assert!(expanded.client_height > collapsed.client_height);
        }
    }

    #[test]
    fn extend_timeout_pill_and_wide_sha256_row_layout_cleanly_without_wrapping() {
        let mut spec = full_spec(false);
        spec.rows = vec![ApprovalMetadataRow {
            label: "SHA-256".into(),
            value: "A".repeat(64),
            masked_value: None,
            monospace: true,
            emphasize: false,
        }];
        let mut no_notice = spec.clone();
        no_notice.mode = ApprovalDialogMode::Credential;
        no_notice.mode_notice = None;

        for dpi in [96_u32, 120, 144, 192] {
            let fonts = WindowFonts::for_dpi(dpi);
            // SAFETY: creates a screen-compatible memory DC solely for font measurement in this test.
            let mem_dc = OwnedMemDc(unsafe { CreateCompatibleDC(ptr::null_mut()) });
            let single_mono_h = measure_single_line(mem_dc.0, fonts.mono.0, &"A".repeat(64)).1;

            for candidate in [&spec, &no_notice] {
                let state = DialogUiState::new(candidate, false);
                let layout = WindowLayout::compute(candidate, &state, dpi, &fonts);
                assert!(layout.countdown_rect.right < layout.extend_timeout_rect.left);
                assert!(layout.extend_timeout_rect.right <= layout.client_width);
                assert!(layout.extend_timeout_rect.top >= layout.progress_track_rect.bottom);
                assert!(layout.timing_rect.top > layout.subtitle_rect.bottom);
                assert!(layout.timing_rect.bottom < layout.header_divider_y);
                if let Some(notice) = layout.mode_notice_rect {
                    assert!(notice.right < layout.countdown_rect.left);
                } else {
                    assert!(layout.headline_rect.right < layout.countdown_rect.left);
                }
                let cx = i32::midpoint(
                    layout.extend_timeout_rect.left,
                    layout.extend_timeout_rect.right,
                );
                let cy = i32::midpoint(
                    layout.extend_timeout_rect.top,
                    layout.extend_timeout_rect.bottom,
                );
                assert!(layout.hit_test_extend_timeout(cx, cy));
                let sha_rect = layout.rows[0].value_rect;
                assert_eq!(
                    sha_rect.bottom - sha_rect.top,
                    single_mono_h,
                    "64-char SHA-256 must fit on a single line at {dpi} DPI"
                );
            }
        }
    }
}
