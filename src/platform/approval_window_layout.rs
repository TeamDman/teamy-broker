use super::approval_dialog_model::ApprovalButtonKind;
use super::approval_dialog_model::ApprovalDialogSpec;
use super::approval_dialog_model::DialogUiState;
use super::approval_window_theme::OwnedMemDc;
use super::approval_window_theme::WindowFonts;
use super::approval_window_theme::scale;
use super::identity;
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

pub(crate) const LOGICAL_WIDTH: i32 = 600;
const LOGICAL_MARGIN: i32 = 24;
const LOGICAL_CARD_PAD_X: i32 = 16;
const LOGICAL_CARD_PAD_Y: i32 = 12;
const LOGICAL_LABEL_COL: i32 = 126;

#[derive(Clone)]
pub(crate) struct RowLayout {
    pub label_rect: RECT,
    pub value_rect: RECT,
    pub value_box_rect: Option<RECT>,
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
    header: RECT,
    badge: RECT,
    countdown: RECT,
    headline: RECT,
    subtitle: RECT,
}

struct SupplyMetrics {
    panel: RECT,
    title: RECT,
    hint: RECT,
    edit: RECT,
}

#[derive(Clone)]
pub(crate) struct WindowLayout {
    pub dpi: u32,
    pub client_width: i32,
    pub client_height: i32,
    pub progress_track_rect: RECT,
    pub header_rect: RECT,
    pub badge_rect: RECT,
    pub countdown_rect: RECT,
    pub headline_rect: RECT,
    pub subtitle_rect: RECT,
    pub card_rect: RECT,
    pub rows: Vec<RowLayout>,
    pub banner_rect: Option<RECT>,
    pub banner_text_rect: Option<RECT>,
    pub supply_panel_rect: Option<RECT>,
    pub supply_title_rect: Option<RECT>,
    pub supply_hint_rect: Option<RECT>,
    pub supply_edit_rect: Option<RECT>,
    pub footer_rect: RECT,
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
        let (card_rect, rows) =
            layout_card(hdc, spec, fonts, dpi, width, margin, header.header.bottom);
        let mut y = card_rect.bottom;

        let (banner_rect, banner_text_rect) =
            layout_banner(hdc, state, fonts, dpi, width, margin, &mut y);
        let supply = layout_supply(hdc, spec, fonts, dpi, width, margin, content_w, &mut y);

        y += scale(14, dpi);
        let footer_h = measure_wrapped_height(hdc, fonts.footer.0, &spec.footer_note, content_w);
        let footer_rect = rect(margin, y, width - margin, y + footer_h);
        y = footer_rect.bottom + scale(16, dpi);

        let (buttons, button_bottom) =
            layout_buttons(hdc, spec, fonts, dpi, width, margin, content_w, y);
        let client_height = button_bottom + scale(20, dpi);

        Self {
            dpi,
            client_width: width,
            client_height,
            progress_track_rect: header.progress_track,
            header_rect: header.header,
            badge_rect: header.badge,
            countdown_rect: header.countdown,
            headline_rect: header.headline,
            subtitle_rect: header.subtitle,
            card_rect,
            rows,
            banner_rect,
            banner_text_rect,
            supply_panel_rect: supply.as_ref().map(|item| item.panel),
            supply_title_rect: supply.as_ref().map(|item| item.title),
            supply_hint_rect: supply.as_ref().map(|item| item.hint),
            supply_edit_rect: supply.as_ref().map(|item| item.edit),
            footer_rect,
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
    let progress_h = scale(4, dpi).max(3);
    let progress_track_rect = rect(0, 0, width, progress_h);
    let header_top = progress_track_rect.bottom;
    let mut y = header_top + scale(16, dpi);

    let badge_text = measure_single_line(hdc, fonts.badge.0, &spec.badge);
    let badge_h = (badge_text.1 + scale(8, dpi)).max(scale(22, dpi));
    let badge_w = (badge_text.0 + scale(20, dpi)).min(content_w - scale(96, dpi));
    let badge_rect = rect(margin, y, margin + badge_w, y + badge_h);

    let countdown_text = measure_single_line(hdc, fonts.countdown.0, "60s left");
    let countdown_w = (countdown_text.0 + scale(20, dpi)).max(scale(84, dpi));
    let countdown_h = (countdown_text.1 + scale(8, dpi)).max(badge_h);
    let countdown_rect = rect(
        width - margin - countdown_w,
        y,
        width - margin,
        y + countdown_h,
    );

    y = badge_rect.bottom.max(countdown_rect.bottom) + scale(10, dpi);
    let headline_h = measure_wrapped_height(hdc, fonts.headline.0, &spec.headline, content_w);
    let headline_rect = rect(margin, y, width - margin, y + headline_h);

    y = headline_rect.bottom + scale(6, dpi);
    let subtitle_h = measure_wrapped_height(hdc, fonts.subtitle.0, &spec.subtitle, content_w);
    let subtitle_rect = rect(margin, y, width - margin, y + subtitle_h);
    let header_rect = rect(0, header_top, width, subtitle_rect.bottom + scale(16, dpi));

    HeaderMetrics {
        progress_track: progress_track_rect,
        header: header_rect,
        badge: badge_rect,
        countdown: countdown_rect,
        headline: headline_rect,
        subtitle: subtitle_rect,
    }
}

fn layout_card(
    hdc: HDC,
    spec: &ApprovalDialogSpec,
    fonts: &WindowFonts,
    dpi: u32,
    width: i32,
    margin: i32,
    header_bottom: i32,
) -> (RECT, Vec<RowLayout>) {
    let card_top = header_bottom + scale(16, dpi);
    let card_pad_x = scale(LOGICAL_CARD_PAD_X, dpi);
    let card_pad_y = scale(LOGICAL_CARD_PAD_Y, dpi);
    let label_col_w = scale(LOGICAL_LABEL_COL, dpi);
    let value_left = margin + card_pad_x + label_col_w + scale(12, dpi);
    let value_right = width - margin - card_pad_x;
    let value_w = (value_right - value_left).max(scale(160, dpi));

    let mut row_y = card_top + card_pad_y;
    let mut rows = Vec::with_capacity(spec.rows.len());
    let row_gap = scale(9, dpi);
    for (index, row) in spec.rows.iter().enumerate() {
        let font = if row.monospace {
            fonts.mono.0
        } else if row.emphasize {
            fonts.value_bold.0
        } else {
            fonts.value.0
        };
        let inset = row.monospace && row.emphasize;
        let box_pad_x = if inset { scale(8, dpi) } else { 0 };
        let box_pad_y = if inset { scale(5, dpi) } else { 0 };
        let text_w = (value_w - box_pad_x * 2).max(scale(120, dpi));
        let label_h = measure_single_line(hdc, fonts.label.0, &row.label).1;
        let value_h = measure_wrapped_height(hdc, font, &row.value, text_w);
        let row_inner_h = (value_h + box_pad_y * 2).max(label_h);

        let label_rect = rect(
            margin + card_pad_x,
            row_y + box_pad_y,
            margin + card_pad_x + label_col_w,
            row_y + box_pad_y + label_h,
        );
        let value_rect = rect(
            value_left + box_pad_x,
            row_y + box_pad_y,
            value_right - box_pad_x,
            row_y + box_pad_y + value_h,
        );
        let value_box_rect = inset.then(|| {
            rect(
                value_left,
                row_y,
                value_right,
                row_y + value_h + box_pad_y * 2,
            )
        });

        row_y += row_inner_h;
        let divider_y = (index + 1 < spec.rows.len()).then(|| {
            let div = row_y + row_gap;
            row_y += row_gap * 2;
            div
        });
        rows.push(RowLayout {
            label_rect,
            value_rect,
            value_box_rect,
            divider_y,
        });
    }
    let card_rect = rect(margin, card_top, width - margin, row_y + card_pad_y);
    (card_rect, rows)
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
    *y += scale(12, dpi);
    let pad_x = scale(14, dpi);
    let pad_y = scale(10, dpi);
    let accent_offset = scale(10, dpi);
    let text_left = margin + accent_offset + pad_x;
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
    *y += scale(12, dpi);
    let pad_x = scale(14, dpi);
    let pad_y = scale(11, dpi);
    let inner_w = content_w - pad_x * 2;
    let title_h = measure_single_line(
        hdc,
        fonts.label.0,
        "MANUAL CREDENTIAL SUPPLY · CAPTURE EXCLUDED",
    )
    .1;
    let hint_h = measure_wrapped_height(hdc, fonts.footer.0, &spec.supply_hint, inner_w);
    let edit_h = scale(32, dpi);

    let title = rect(
        margin + pad_x,
        *y + pad_y,
        width - margin - pad_x,
        *y + pad_y + title_h,
    );
    let hint_top = title.bottom + scale(4, dpi);
    let hint = rect(
        margin + pad_x,
        hint_top,
        width - margin - pad_x,
        hint_top + hint_h,
    );
    let edit_top = hint.bottom + scale(8, dpi);
    let edit = rect(
        margin + pad_x,
        edit_top,
        width - margin - pad_x,
        edit_top + edit_h,
    );
    let panel = rect(margin, *y, width - margin, edit.bottom + pad_y);
    *y = panel.bottom;
    Some(SupplyMetrics {
        panel,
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
    let button_h = scale(36, dpi);
    let button_pad_x = scale(16, dpi);
    let button_min_w = scale(88, dpi);
    let button_gap = scale(10, dpi);

    let mut specs = vec![(ApprovalButtonKind::Approve, spec.approve_label.clone())];
    if spec.show_supply_section {
        specs.push((ApprovalButtonKind::Supply, spec.supply_label.clone()));
    }
    specs.push((ApprovalButtonKind::Deny, spec.deny_label.clone()));

    let mut widths: Vec<i32> = specs
        .iter()
        .map(|(_, label)| {
            (measure_single_line(hdc, fonts.button.0, label).0 + button_pad_x * 2).max(button_min_w)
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
    use crate::platform::approval_dialog_model::ApprovalDialogMode;
    use crate::platform::approval_dialog_model::ApprovalMetadataRow;
    use crate::platform::approval_dialog_model::ApprovalStatusBanner;
    use crate::platform::approval_dialog_model::BannerTone;

    fn full_spec(show_supply_section: bool) -> ApprovalDialogSpec {
        ApprovalDialogSpec {
            mode: ApprovalDialogMode::Credential,
            window_title: "teamy-broker item approval".into(),
            badge: "CREDENTIAL REQUEST".into(),
            headline: "Approve credential access".into(),
            subtitle: "Fixed 15-minute hard lease from approval. Timing out denies.".into(),
            rows: vec![
                ApprovalMetadataRow {
                    label: "REQUESTING APP".into(),
                    value: "teamy-tts  (PID 4242)".into(),
                    monospace: false,
                    emphasize: true,
                },
                ApprovalMetadataRow {
                    label: "SECRET REF".into(),
                    value: "op://YourVault/YourItem/credential".into(),
                    monospace: true,
                    emphasize: true,
                },
                ApprovalMetadataRow {
                    label: "DESTINATION".into(),
                    value: "https://api.example.invalid/v1/text-to-speech/very-long-unbroken-segment-for-wrapping-check".into(),
                    monospace: true,
                    emphasize: false,
                },
                ApprovalMetadataRow {
                    label: "PURPOSE".into(),
                    value: "Synthesize high-definition narration audio for the local preview studio and verify multi-line layout wrapping cleanly.".into(),
                    monospace: false,
                    emphasize: false,
                },
            ],
            initial_banner: Some(ApprovalStatusBanner {
                tone: BannerTone::Info,
                text: "Choose desktop 1Password, masked manual supply, or Deny.".into(),
            }),
            approve_label: "Use desktop 1Password".into(),
            deny_label: "Deny".into(),
            supply_label: "Send entered credential".into(),
            supply_hint: "Masked manual entry (capture-excluded).".into(),
            footer_note: "Cooperative same-user boundary. Closing or timing out denies.".into(),
            show_supply_section,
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
            assert!(layout.client_height > layout.header_rect.bottom);
            assert!(layout.header_rect.bottom < layout.card_rect.top);
            let banner = layout.banner_rect.expect("banner expected");
            assert!(layout.card_rect.bottom < banner.top);
            let supply = layout.supply_panel_rect.expect("supply expected");
            assert!(banner.bottom < supply.top);
            assert!(supply.bottom < layout.footer_rect.top);
            assert_eq!(layout.buttons.len(), 3);
            for pair in layout.buttons.windows(2) {
                assert!(pair[0].rect.right < pair[1].rect.left);
                assert_eq!(pair[0].rect.top, pair[1].rect.top);
            }
            for button in &layout.buttons {
                assert!(button.rect.top > layout.footer_rect.bottom);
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
}
