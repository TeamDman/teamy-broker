use super::extend_timeout_button_state::ExtendTimeoutButtonState;
use crate::broker::approval_deadline_snapshot::ApprovalDeadlineSnapshot;
use crate::broker::approval_deadline_snapshot::format_extension_label;
use crate::broker::approval_deadline_snapshot::format_started_clock_local;
use crate::broker::grants::ApprovalDuration;
use crate::broker::preferences::APPROVAL_DIALOG_EXTENSION_STEP_SECONDS;
use crate::broker::preferences::APPROVAL_DIALOG_MAX_TIMEOUT_SECONDS;
use crate::broker::preferences::APPROVAL_DIALOG_TIMEOUT_SECONDS;
use crate::broker::preferences::ApprovalCooldowns;
use crate::broker::preferences::MaxGrantDurationSeconds;
use crate::broker::preferences::UserPreferences;
use crate::broker::shared_preview::SharedPreview;
use crate::protocol::SensitivityTier;
use std::sync::atomic::Ordering;
use std::time::Instant;

pub(crate) const APPROVE: i32 = 100;
pub(crate) const DENY: i32 = 101;
pub(crate) const SUPPLY: i32 = 102;
pub(crate) const CLOSED: i32 = 2;
pub(crate) const TOTAL_TIMEOUT_MS: u64 = APPROVAL_DIALOG_TIMEOUT_SECONDS * 1_000;
pub(crate) const TOTAL_TIMEOUT_US: u64 = TOTAL_TIMEOUT_MS * 1_000;
#[cfg(test)]
pub(crate) const MAX_TOTAL_TIMEOUT_MS: u64 = APPROVAL_DIALOG_MAX_TIMEOUT_SECONDS * 1_000;
pub(crate) const EXTEND_TIMEOUT_LABEL: &str = "+30s";
const _: () = assert!(APPROVAL_DIALOG_EXTENSION_STEP_SECONDS == 30);

/// Visual mode of the custom approval window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ApprovalDialogMode {
    Credential,
    AppSigning,
    ServiceUpdateSigning,
    LocalTlsCertificate,
    SyntheticFixture,
    PreviewDummy,
}

impl ApprovalDialogMode {
    #[must_use]
    pub const fn sensitivity_tier(self) -> SensitivityTier {
        match self {
            Self::Credential | Self::SyntheticFixture | Self::PreviewDummy => {
                SensitivityTier::StandardSecret
            }
            Self::AppSigning => SensitivityTier::AppCodeSigning,
            Self::ServiceUpdateSigning => SensitivityTier::PrivilegedServiceUpdate,
            Self::LocalTlsCertificate => SensitivityTier::LocalTlsCertificate,
        }
    }

    #[must_use]
    pub const fn supports_duration_selector(self) -> bool {
        matches!(
            self,
            Self::Credential | Self::AppSigning | Self::ServiceUpdateSigning
        )
    }
}

/// One labeled metadata entry displayed in the request details table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ApprovalMetadataRow {
    pub label: String,
    pub value: String,
    /// Optional masked/compact default text shown before the user toggles `Show`.
    pub masked_value: Option<String>,
    pub monospace: bool,
    pub emphasize: bool,
}

impl ApprovalMetadataRow {
    #[must_use]
    pub const fn is_revealable(&self) -> bool {
        self.masked_value.is_some()
    }

    #[must_use]
    pub fn display_text(&self, revealed: bool) -> &str {
        if revealed {
            &self.value
        } else {
            self.masked_value.as_deref().unwrap_or(&self.value)
        }
    }
}

/// Severity tone for an inline dynamic status message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BannerTone {
    Info,
    Warning,
    Error,
}

/// Inline status message shown only for non-default or dynamic state changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ApprovalStatusBanner {
    pub tone: BannerTone,
    pub text: String,
}

/// Action buttons rendered in the bottom action bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ApprovalButtonKind {
    Approve,
    Supply,
    Deny,
}

impl ApprovalButtonKind {
    #[must_use]
    pub const fn id(self) -> i32 {
        match self {
            Self::Approve => APPROVE,
            Self::Supply => SUPPLY,
            Self::Deny => DENY,
        }
    }

    #[must_use]
    const fn index(self) -> usize {
        match self {
            Self::Approve => 0,
            Self::Supply => 1,
            Self::Deny => 2,
        }
    }
}

/// Keyboard focus target inside the custom approval window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FocusTarget {
    ExtendTimeout,
    RowReveal(usize),
    DurationSelector,
    SecretInput,
    Button(ApprovalButtonKind),
}

/// Complete non-secret content model rendered by the custom approval window.
#[derive(Debug, Clone)]
pub(crate) struct ApprovalDialogSpec {
    pub mode: ApprovalDialogMode,
    pub window_title: String,
    /// Shown only for non-default modes (test preview / synthetic fixture), never on normal requests.
    pub mode_notice: Option<String>,
    pub headline: String,
    pub subtitle: String,
    pub rows: Vec<ApprovalMetadataRow>,
    pub initial_banner: Option<ApprovalStatusBanner>,
    pub approve_label: String,
    pub deny_label: String,
    pub supply_label: String,
    pub supply_hint: Option<String>,
    pub footer_note: String,
    pub show_supply_section: bool,
    pub cooldowns: ApprovalCooldowns,
    /// Permitted consent duration presets (`Once15m` first); empty hides the selector row.
    pub duration_options: Vec<ApprovalDuration>,
}

impl ApprovalDialogSpec {
    #[must_use]
    pub const fn with_cooldowns(mut self, cooldowns: ApprovalCooldowns) -> Self {
        self.cooldowns = cooldowns;
        self
    }

    #[must_use]
    pub fn with_max_grant_duration(mut self, max_grant_duration: MaxGrantDurationSeconds) -> Self {
        if self.mode == ApprovalDialogMode::Credential {
            let options = ApprovalDuration::available_for_cap(max_grant_duration.as_u64());
            self.duration_options = if options.len() > 1 {
                options
            } else {
                Vec::new()
            };
            self.subtitle = ApprovalDuration::Once15m.subtitle().into();
        }
        self
    }

    #[must_use]
    pub fn with_tier_preferences(mut self, preferences: UserPreferences) -> Self {
        if self.mode.supports_duration_selector() {
            let tier = self.mode.sensitivity_tier();
            let options = ApprovalDuration::available_for_tier(
                tier,
                preferences.max_grant_duration_for_tier(tier),
            );
            self.duration_options = if options.len() > 1 {
                options
            } else {
                Vec::new()
            };
            self.subtitle = ApprovalDuration::Once15m.subtitle_for_tier(tier).into();
        }
        self
    }

    #[must_use]
    pub fn show_duration_selector(&self) -> bool {
        self.duration_options.len() > 1
    }
}

/// Pure UI interaction state for the custom approval window.
#[derive(Debug, Clone)]
pub(crate) struct DialogUiState {
    button_enabled: [bool; 3],
    duration_selector_enabled: bool,
    pub duration_options: Vec<ApprovalDuration>,
    pub selected_duration: ApprovalDuration,
    pub hovered_duration: Option<ApprovalDuration>,
    pub revealed_rows: Vec<bool>,
    pub revealable_rows: Vec<usize>,
    pub hovered_reveal: Option<usize>,
    pub has_secret_input: bool,
    pub focused: FocusTarget,
    pub hovered: Option<ApprovalButtonKind>,
    pub pressed: Option<ApprovalButtonKind>,
    pub status_banner: Option<ApprovalStatusBanner>,
    pub started_unix_ms: u64,
    pub elapsed_secs: u64,
    pub extension_count: u32,
    pub extension_added_secs: u64,
    pub remaining_us: u64,
    pub progress_scale_us: u64,
    pub extend_timeout: ExtendTimeoutButtonState,
    pub cooldowns: ApprovalCooldowns,
    pub approve_arming_remaining_us: u64,
    pub deny_arming_remaining_us: u64,
}

const fn remaining_cooldown_seconds(remaining_us: u64, max_secs: u64) -> u64 {
    if remaining_us == 0 {
        0
    } else {
        let secs = remaining_us.div_ceil(1_000_000);
        if secs > max_secs { max_secs } else { secs }
    }
}

impl DialogUiState {
    #[must_use]
    pub fn new(spec: &ApprovalDialogSpec, has_secret_input: bool) -> Self {
        let supply_ready = spec.show_supply_section && has_secret_input;
        let show_duration = spec.show_duration_selector();
        let revealable_rows = spec
            .rows
            .iter()
            .enumerate()
            .filter_map(|(index, row)| row.is_revealable().then_some(index))
            .collect();
        Self {
            button_enabled: [true, supply_ready, true],
            duration_selector_enabled: show_duration,
            duration_options: if show_duration {
                spec.duration_options.clone()
            } else {
                Vec::new()
            },
            // Always defaults strictly to Once15m so accidental confirmation never remembers consent.
            selected_duration: ApprovalDuration::Once15m,
            hovered_duration: None,
            revealed_rows: vec![false; spec.rows.len()],
            revealable_rows,
            hovered_reveal: None,
            has_secret_input: supply_ready,
            // Denial is always the default keyboard target.
            focused: FocusTarget::Button(ApprovalButtonKind::Deny),
            hovered: None,
            pressed: None,
            status_banner: spec.initial_banner.clone(),
            started_unix_ms: 0,
            elapsed_secs: 0,
            extension_count: 0,
            extension_added_secs: 0,
            remaining_us: TOTAL_TIMEOUT_US,
            progress_scale_us: TOTAL_TIMEOUT_US,
            extend_timeout: if APPROVAL_DIALOG_MAX_TIMEOUT_SECONDS > APPROVAL_DIALOG_TIMEOUT_SECONDS
            {
                ExtendTimeoutButtonState::Idle
            } else {
                ExtendTimeoutButtonState::Disabled
            },
            cooldowns: spec.cooldowns,
            approve_arming_remaining_us: spec.cooldowns.approve_micros(),
            deny_arming_remaining_us: spec.cooldowns.deny_micros(),
        }
    }

    /// Dynamic subtitle reflecting the active consent duration on credential or signing prompts.
    #[must_use]
    pub fn effective_subtitle<'a>(&self, spec: &'a ApprovalDialogSpec) -> &'a str {
        if spec.mode.supports_duration_selector() {
            self.selected_duration
                .subtitle_for_tier(spec.mode.sensitivity_tier())
        } else {
            &spec.subtitle
        }
    }

    #[must_use]
    pub fn is_duration_selector_enabled(&self) -> bool {
        self.duration_selector_enabled && self.duration_options.len() > 1
    }

    /// Select an explicit permitted consent duration, returning whether the selection changed.
    pub fn select_duration(&mut self, duration: ApprovalDuration) -> bool {
        if !self.is_duration_selector_enabled() || !self.duration_options.contains(&duration) {
            return false;
        }
        if self.selected_duration == duration {
            return false;
        }
        self.selected_duration = duration;
        true
    }

    /// Step the selected consent duration directionally without wrapping from `Once15m` to the longest cap.
    pub fn step_duration(&mut self, reverse: bool) -> bool {
        if !self.is_duration_selector_enabled() {
            return false;
        }
        let current = self
            .duration_options
            .iter()
            .position(|item| *item == self.selected_duration)
            .unwrap_or(0);
        let next = if reverse {
            current.saturating_sub(1)
        } else {
            (current + 1).min(self.duration_options.len().saturating_sub(1))
        };
        let target = self.duration_options[next];
        if target == self.selected_duration {
            return false;
        }
        self.selected_duration = target;
        true
    }

    /// Reset selection back to the safest option (`Once15m`).
    pub fn select_first_duration(&mut self) -> bool {
        let Some(&first) = self.duration_options.first() else {
            return false;
        };
        self.select_duration(first)
    }

    /// Jump selection to the longest permitted option.
    pub fn select_last_duration(&mut self) -> bool {
        let Some(&last) = self.duration_options.last() else {
            return false;
        };
        self.select_duration(last)
    }

    /// Update approve and deny cooldown timers from elapsed visible microseconds.
    pub const fn update_visible_elapsed_us(&mut self, visible_micros: u64) {
        self.approve_arming_remaining_us = self
            .cooldowns
            .approve_micros()
            .saturating_sub(visible_micros);
        self.deny_arming_remaining_us = self.cooldowns.deny_micros().saturating_sub(visible_micros);
    }

    /// Whole seconds remaining before consent buttons become active (`0` once armed).
    #[must_use]
    pub const fn approve_arming_seconds(&self) -> u64 {
        remaining_cooldown_seconds(
            self.approve_arming_remaining_us,
            self.cooldowns.approve_seconds(),
        )
    }

    /// Whole seconds remaining before the deny button becomes active (`0` once armed).
    #[must_use]
    pub const fn deny_arming_seconds(&self) -> u64 {
        remaining_cooldown_seconds(self.deny_arming_remaining_us, self.cooldowns.deny_seconds())
    }

    /// Whole seconds remaining before `kind` enables from its configured cooldown (`0` once armed or disabled).
    #[must_use]
    pub const fn button_arming_seconds(&self, kind: ApprovalButtonKind) -> u64 {
        if !self.button_enabled[kind.index()] {
            return 0;
        }
        match kind {
            ApprovalButtonKind::Approve | ApprovalButtonKind::Supply => {
                self.approve_arming_seconds()
            }
            ApprovalButtonKind::Deny => self.deny_arming_seconds(),
        }
    }

    #[must_use]
    pub const fn is_button_enabled(&self, kind: ApprovalButtonKind) -> bool {
        if !self.button_enabled[kind.index()] {
            return false;
        }
        match kind {
            ApprovalButtonKind::Approve | ApprovalButtonKind::Supply => {
                self.approve_arming_remaining_us == 0
            }
            ApprovalButtonKind::Deny => self.deny_arming_remaining_us == 0,
        }
    }

    pub fn set_button_enabled(&mut self, kind: ApprovalButtonKind, enabled: bool) {
        self.button_enabled[kind.index()] = enabled;
        if !enabled && self.focused == FocusTarget::Button(kind) {
            self.focused = FocusTarget::Button(ApprovalButtonKind::Deny);
        }
        if !enabled && self.hovered == Some(kind) {
            self.hovered = None;
        }
        if !enabled && self.pressed == Some(kind) {
            self.pressed = None;
        }
    }

    /// Whether metadata row `row_index` is currently revealed (`false` by default).
    #[must_use]
    pub fn is_row_revealed(&self, row_index: usize) -> bool {
        self.revealed_rows.get(row_index).copied().unwrap_or(false)
    }

    /// Toggle masked vs revealed display for a revealable row, returning whether the row changed.
    pub fn toggle_row_reveal(&mut self, row_index: usize) -> bool {
        if !self.revealable_rows.contains(&row_index) {
            return false;
        }
        if let Some(slot) = self.revealed_rows.get_mut(row_index) {
            *slot = !*slot;
            true
        } else {
            false
        }
    }

    /// Synchronize remaining timeout and `+30s` availability with the live dialog deadline.
    pub fn sync_timeout(&mut self, remaining_us: u64, can_extend_timeout: bool) {
        self.remaining_us = remaining_us;
        self.progress_scale_us = self.progress_scale_us.max(remaining_us);
        self.set_can_extend_timeout(can_extend_timeout);
    }

    /// Synchronize countdown, progress scale, started time, elapsed age, extension counters, and
    /// `+30s` availability from the authoritative server deadline snapshot.
    pub fn sync_deadline(
        &mut self,
        snapshot: &ApprovalDeadlineSnapshot,
        now: Instant,
        can_extend_timeout: bool,
    ) {
        let initial_us =
            u64::try_from(snapshot.initial_duration.as_micros()).unwrap_or(TOTAL_TIMEOUT_US);
        let remaining_us = snapshot.remaining_us_at(now);
        self.started_unix_ms = snapshot.started_unix_ms;
        self.elapsed_secs = snapshot.elapsed_secs_at(now);
        self.extension_count = snapshot.extension_count;
        self.extension_added_secs = snapshot.extension_added_secs;
        self.progress_scale_us = self.progress_scale_us.max(initial_us).max(remaining_us);
        self.sync_timeout(remaining_us, can_extend_timeout);
    }

    /// Formatted remaining countdown label (e.g. `138s left`).
    #[must_use]
    pub fn countdown_label(&self) -> String {
        format!("{}s left", self.countdown_seconds())
    }

    /// Formatted request start time and elapsed age (e.g. `Started 17:27:01 · 42s ago`).
    #[must_use]
    pub fn started_elapsed_label(&self) -> String {
        format!(
            "Started {} \u{00b7} {}s ago",
            format_started_clock_local(self.started_unix_ms),
            self.elapsed_secs
        )
    }

    /// Formatted extension indicator whenever extended (e.g. `+90s added (3× +30s)`).
    #[must_use]
    pub fn extension_label(&self) -> Option<String> {
        format_extension_label(self.extension_count, self.extension_added_secs)
    }

    pub fn set_can_extend_timeout(&mut self, enabled: bool) {
        self.extend_timeout.set_enabled(enabled);
        if !enabled && self.focused == FocusTarget::ExtendTimeout {
            self.focused = FocusTarget::Button(ApprovalButtonKind::Deny);
        }
    }

    #[must_use]
    pub fn focus_ring_order(&self) -> Vec<FocusTarget> {
        let mut order = Vec::with_capacity(self.revealable_rows.len() + 6);
        if self.extend_timeout.is_enabled() {
            order.push(FocusTarget::ExtendTimeout);
        }
        for &row_index in &self.revealable_rows {
            order.push(FocusTarget::RowReveal(row_index));
        }
        if self.is_duration_selector_enabled() {
            order.push(FocusTarget::DurationSelector);
        }
        if self.has_secret_input {
            order.push(FocusTarget::SecretInput);
        }
        for kind in [
            ApprovalButtonKind::Approve,
            ApprovalButtonKind::Supply,
            ApprovalButtonKind::Deny,
        ] {
            if self.is_button_enabled(kind) {
                order.push(FocusTarget::Button(kind));
            }
        }
        order
    }

    pub fn advance_focus(&mut self, reverse: bool) -> FocusTarget {
        let order = self.focus_ring_order();
        if order.is_empty() {
            self.focused = FocusTarget::Button(ApprovalButtonKind::Deny);
            return self.focused;
        }
        let current = order.iter().position(|target| *target == self.focused);
        let next = match current {
            Some(index) if reverse => {
                if index == 0 {
                    order.len() - 1
                } else {
                    index - 1
                }
            }
            Some(index) => (index + 1) % order.len(),
            None if reverse => order.len() - 1,
            None => 0,
        };
        self.focused = order[next];
        self.focused
    }

    #[must_use]
    pub fn countdown_seconds(&self) -> u64 {
        self.remaining_us
            .div_ceil(1_000_000)
            .min(APPROVAL_DIALOG_MAX_TIMEOUT_SECONDS)
    }

    /// Compute `(full_pixels, edge_alpha_0_to_255)` for smooth sub-pixel progress bar rendering.
    #[must_use]
    pub fn progress_subpixel(&self, track_width: i32) -> (i32, u8) {
        if track_width <= 0 || self.remaining_us == 0 {
            return (0, 0);
        }
        let scale_us = self.progress_scale_us.max(TOTAL_TIMEOUT_US);
        let clamped = self.remaining_us.min(scale_us);
        let width_u64 = u64::try_from(track_width).unwrap_or(0);
        // Scale by 256 so each pixel column carries 8-bit fractional edge coverage.
        let fixed_256 = (u128::from(width_u64) * 256 * u128::from(clamped)) / u128::from(scale_us);
        let full = i32::try_from(fixed_256 / 256)
            .unwrap_or(track_width)
            .min(track_width);
        let frac = if full >= track_width {
            0
        } else {
            u8::try_from(fixed_256 % 256).unwrap_or(0)
        };
        (full, frac)
    }

    /// Update live status feedback from shared desktop/phone coordination.
    /// Returns true if any displayed status or button enabled state changed.
    pub fn sync_shared_feedback(&mut self, shared: &SharedPreview) -> bool {
        if !shared.is_credential() {
            return false;
        }
        let provider_failed = shared.provider_failed.load(Ordering::Acquire);
        let provider_requested = shared.provider_requested.load(Ordering::Acquire);
        let desired_banner = if shared.synthetic_fixture() {
            if provider_failed {
                Some(ApprovalStatusBanner {
                    tone: BannerTone::Error,
                    text: "Fixture provider failed. Enter teamy-fixture-input-v1 or deny.".into(),
                })
            } else if provider_requested {
                Some(ApprovalStatusBanner {
                    tone: BannerTone::Info,
                    text: "Waiting for fixture provider. Manual entry and Deny remain available."
                        .into(),
                })
            } else {
                None
            }
        } else if provider_failed {
            Some(ApprovalStatusBanner {
                tone: BannerTone::Error,
                text: "1Password read failed. Enter credential manually or deny.".into(),
            })
        } else if provider_requested {
            Some(ApprovalStatusBanner {
                tone: BannerTone::Info,
                text: "Waiting for 1Password unlock. Manual entry and Deny remain available."
                    .into(),
            })
        } else {
            None
        };

        let mut changed = false;
        if provider_requested && self.button_enabled[ApprovalButtonKind::Approve.index()] {
            self.set_button_enabled(ApprovalButtonKind::Approve, false);
            changed = true;
        }
        if provider_requested && self.duration_selector_enabled {
            self.duration_selector_enabled = false;
            self.hovered_duration = None;
            if self.focused == FocusTarget::DurationSelector {
                self.focused = FocusTarget::Button(ApprovalButtonKind::Deny);
            }
            changed = true;
        }
        if (provider_requested || provider_failed) && self.status_banner != desired_banner {
            self.status_banner = desired_banner;
            changed = true;
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::broker::preferences::ApprovalCooldownSeconds;

    fn sample_spec(show_supply_section: bool) -> ApprovalDialogSpec {
        ApprovalDialogSpec {
            mode: ApprovalDialogMode::Credential,
            window_title: "teamy-broker item approval".into(),
            mode_notice: None,
            headline: "Allow teamy-tts to read this secret?".into(),
            subtitle: "15-minute lease from approval. Does not renew on use.".into(),
            rows: vec![ApprovalMetadataRow {
                label: "Account".into(),
                value: "synthetic".into(),
                masked_value: None,
                monospace: true,
                emphasize: false,
            }],
            initial_banner: None,
            approve_label: "Use desktop 1Password".into(),
            deny_label: "Deny".into(),
            supply_label: "Send credential".into(),
            supply_hint: None,
            footer_note: "Closing, Esc, or timeout denies.".into(),
            show_supply_section,
            cooldowns: ApprovalCooldowns::default(),
            duration_options: Vec::new(),
        }
    }

    #[test]
    fn duration_selector_defaults_to_once_15m_keeps_deny_focus_and_clamps_keyboard_stepping() {
        let spec = sample_spec(false)
            .with_max_grant_duration(MaxGrantDurationSeconds::try_from(14_400).unwrap());
        assert_eq!(
            spec.duration_options,
            vec![
                ApprovalDuration::Once15m,
                ApprovalDuration::OneHour,
                ApprovalDuration::FourHours,
            ]
        );
        let mut state = DialogUiState::new(&spec, false);
        assert_eq!(state.selected_duration, ApprovalDuration::Once15m);
        assert_eq!(state.focused, FocusTarget::Button(ApprovalButtonKind::Deny));
        assert_eq!(
            state.effective_subtitle(&spec),
            "15-minute lease from approval. Not remembered."
        );

        // Left arrow from Once15m must clamp safely instead of wrapping to the longest option.
        assert!(!state.step_duration(true));
        assert_eq!(state.selected_duration, ApprovalDuration::Once15m);

        // Right arrow advances cleanly through allowed presets and updates dynamic subtitle.
        assert!(state.step_duration(false));
        assert_eq!(state.selected_duration, ApprovalDuration::OneHour);
        assert_eq!(
            state.effective_subtitle(&spec),
            "Remembered for 1 hour (active lease up to 1 hour; revocable anytime)."
        );
        assert!(state.step_duration(false));
        assert_eq!(state.selected_duration, ApprovalDuration::FourHours);
        assert_eq!(
            state.effective_subtitle(&spec),
            "Remembered for 4 hours (active lease up to 4 hours; revocable anytime)."
        );
        assert!(!state.step_duration(false));
        assert_eq!(state.selected_duration, ApprovalDuration::FourHours);

        // Selecting a disallowed preset above the configured cap is rejected.
        assert!(!state.select_duration(ApprovalDuration::SevenDays));
        assert_eq!(state.selected_duration, ApprovalDuration::FourHours);

        // Home resets to Once15m; focus ring includes DurationSelector before buttons.
        assert!(state.select_first_duration());
        assert_eq!(state.selected_duration, ApprovalDuration::Once15m);
        state.update_visible_elapsed_us(3_000_000);
        assert_eq!(
            state.focus_ring_order(),
            vec![
                FocusTarget::ExtendTimeout,
                FocusTarget::DurationSelector,
                FocusTarget::Button(ApprovalButtonKind::Approve),
                FocusTarget::Button(ApprovalButtonKind::Deny),
            ]
        );
    }

    #[test]
    fn zero_max_grant_duration_hides_selector_and_keeps_once_15m() {
        let spec = sample_spec(false)
            .with_max_grant_duration(MaxGrantDurationSeconds::try_from(0).unwrap());
        assert!(!spec.show_duration_selector());
        let state = DialogUiState::new(&spec, false);
        assert!(!state.is_duration_selector_enabled());
        assert_eq!(state.selected_duration, ApprovalDuration::Once15m);
    }

    #[test]
    fn default_cooldowns_block_deny_for_one_second_and_consent_buttons_for_three_seconds() {
        let spec = sample_spec(true);
        let mut state = DialogUiState::new(&spec, true);
        assert_eq!(state.approve_arming_seconds(), 3);
        assert_eq!(state.deny_arming_seconds(), 1);
        assert_eq!(state.button_arming_seconds(ApprovalButtonKind::Approve), 3);
        assert_eq!(state.button_arming_seconds(ApprovalButtonKind::Supply), 3);
        assert_eq!(state.button_arming_seconds(ApprovalButtonKind::Deny), 1);
        assert!(!state.is_button_enabled(ApprovalButtonKind::Approve));
        assert!(!state.is_button_enabled(ApprovalButtonKind::Supply));
        assert!(!state.is_button_enabled(ApprovalButtonKind::Deny));
        assert_eq!(
            state.focus_ring_order(),
            vec![FocusTarget::ExtendTimeout, FocusTarget::SecretInput]
        );

        // Just before 1 second, Deny is still cooling down.
        state.update_visible_elapsed_us(999_999);
        assert_eq!(state.deny_arming_seconds(), 1);
        assert_eq!(state.approve_arming_seconds(), 3);
        assert!(!state.is_button_enabled(ApprovalButtonKind::Deny));

        // At 1 second, Deny becomes active while Approve/Supply still have 2 seconds left.
        state.update_visible_elapsed_us(1_000_000);
        assert_eq!(state.deny_arming_seconds(), 0);
        assert_eq!(state.approve_arming_seconds(), 2);
        assert!(state.is_button_enabled(ApprovalButtonKind::Deny));
        assert!(!state.is_button_enabled(ApprovalButtonKind::Approve));
        assert!(!state.is_button_enabled(ApprovalButtonKind::Supply));
        assert_eq!(
            state.focus_ring_order(),
            vec![
                FocusTarget::ExtendTimeout,
                FocusTarget::SecretInput,
                FocusTarget::Button(ApprovalButtonKind::Deny),
            ]
        );

        // Just before 3 seconds, Approve/Supply still show 1s remaining.
        state.update_visible_elapsed_us(2_999_999);
        assert_eq!(state.approve_arming_seconds(), 1);
        assert!(!state.is_button_enabled(ApprovalButtonKind::Approve));
        assert!(!state.is_button_enabled(ApprovalButtonKind::Supply));

        // At 3 seconds, all buttons are enabled.
        state.update_visible_elapsed_us(3_000_000);
        assert_eq!(state.approve_arming_seconds(), 0);
        assert_eq!(state.deny_arming_seconds(), 0);
        assert!(state.is_button_enabled(ApprovalButtonKind::Approve));
        assert!(state.is_button_enabled(ApprovalButtonKind::Supply));
        assert!(state.is_button_enabled(ApprovalButtonKind::Deny));
    }

    #[test]
    fn custom_zero_and_asymmetric_cooldowns_keep_deny_as_initial_focus() {
        let zero = sample_spec(false).with_cooldowns(ApprovalCooldowns {
            approve: ApprovalCooldownSeconds::try_from(0).unwrap(),
            deny: ApprovalCooldownSeconds::try_from(0).unwrap(),
        });
        let zero_state = DialogUiState::new(&zero, false);
        assert!(zero_state.is_button_enabled(ApprovalButtonKind::Approve));
        assert!(zero_state.is_button_enabled(ApprovalButtonKind::Deny));
        assert_eq!(
            zero_state.button_arming_seconds(ApprovalButtonKind::Approve),
            0
        );
        assert_eq!(
            zero_state.button_arming_seconds(ApprovalButtonKind::Deny),
            0
        );

        let asymmetric = sample_spec(false).with_cooldowns(ApprovalCooldowns {
            approve: ApprovalCooldownSeconds::try_from(0).unwrap(),
            deny: ApprovalCooldownSeconds::try_from(2).unwrap(),
        });
        let asym_state = DialogUiState::new(&asymmetric, false);
        assert_eq!(
            asym_state.focused,
            FocusTarget::Button(ApprovalButtonKind::Deny),
            "default focus must remain Deny even when Approve has zero cooldown"
        );
        assert!(asym_state.is_button_enabled(ApprovalButtonKind::Approve));
        assert!(!asym_state.is_button_enabled(ApprovalButtonKind::Deny));
        assert_eq!(
            asym_state.button_arming_seconds(ApprovalButtonKind::Deny),
            2
        );
    }

    #[test]
    fn advancing_focus_while_all_buttons_are_cooling_down_only_reaches_non_approving_controls() {
        let spec = sample_spec(false);
        let mut state = DialogUiState::new(&spec, false);
        assert_eq!(state.focus_ring_order(), vec![FocusTarget::ExtendTimeout]);
        assert_eq!(state.advance_focus(false), FocusTarget::ExtendTimeout);
        state.set_can_extend_timeout(false);
        assert_eq!(state.focused, FocusTarget::Button(ApprovalButtonKind::Deny));
        assert_eq!(state.focus_ring_order(), [] as [FocusTarget; 0]);
        assert_eq!(
            state.advance_focus(false),
            FocusTarget::Button(ApprovalButtonKind::Deny)
        );
        assert_eq!(
            state.advance_focus(true),
            FocusTarget::Button(ApprovalButtonKind::Deny)
        );
    }

    #[test]
    fn focus_defaults_to_deny_and_cycles_enabled_controls() {
        let spec = sample_spec(true);
        let mut state = DialogUiState::new(&spec, true);
        state.update_visible_elapsed_us(3_000_000);
        assert_eq!(state.focused, FocusTarget::Button(ApprovalButtonKind::Deny));
        assert_eq!(state.advance_focus(false), FocusTarget::ExtendTimeout);
        assert_eq!(state.advance_focus(false), FocusTarget::SecretInput);
        assert_eq!(
            state.advance_focus(false),
            FocusTarget::Button(ApprovalButtonKind::Approve)
        );
        assert_eq!(
            state.advance_focus(false),
            FocusTarget::Button(ApprovalButtonKind::Supply)
        );
        assert_eq!(
            state.advance_focus(false),
            FocusTarget::Button(ApprovalButtonKind::Deny)
        );
        assert_eq!(
            state.advance_focus(true),
            FocusTarget::Button(ApprovalButtonKind::Supply)
        );
    }

    #[test]
    fn disabling_focused_button_falls_back_to_deny() {
        let spec = sample_spec(false);
        let mut state = DialogUiState::new(&spec, false);
        state.update_visible_elapsed_us(3_000_000);
        state.focused = FocusTarget::Button(ApprovalButtonKind::Approve);
        state.hovered = Some(ApprovalButtonKind::Approve);
        state.set_button_enabled(ApprovalButtonKind::Approve, false);
        assert_eq!(state.focused, FocusTarget::Button(ApprovalButtonKind::Deny));
        assert_eq!(state.hovered, None);
        assert_eq!(
            state.focus_ring_order(),
            vec![
                FocusTarget::ExtendTimeout,
                FocusTarget::Button(ApprovalButtonKind::Deny),
            ]
        );
    }

    #[test]
    fn supply_stays_disabled_when_capture_exclusion_failed() {
        let spec = sample_spec(true);
        let mut state = DialogUiState::new(&spec, false);
        state.update_visible_elapsed_us(3_000_000);
        assert!(!state.has_secret_input);
        assert!(!state.is_button_enabled(ApprovalButtonKind::Supply));
        assert_eq!(
            state.focus_ring_order(),
            vec![
                FocusTarget::ExtendTimeout,
                FocusTarget::Button(ApprovalButtonKind::Approve),
                FocusTarget::Button(ApprovalButtonKind::Deny),
            ]
        );
    }

    #[test]
    fn countdown_and_subpixel_progress_interpolate_smoothly() {
        let spec = sample_spec(false);
        let mut state = DialogUiState::new(&spec, false);
        assert_eq!(state.countdown_seconds(), 60);
        assert_eq!(state.progress_subpixel(600), (600, 0));

        // 50% time -> exact half width
        state.remaining_us = TOTAL_TIMEOUT_US / 2;
        assert_eq!(state.countdown_seconds(), 30);
        assert_eq!(state.progress_subpixel(600), (300, 0));

        // 50 ms step on a 600px/60s bar moves half a pixel -> sub-pixel coverage 128/256
        state.remaining_us = TOTAL_TIMEOUT_US / 2 - 50_000;
        assert_eq!(state.progress_subpixel(600), (299, 128));

        state.remaining_us = 0;
        assert_eq!(state.countdown_seconds(), 0);
        assert_eq!(state.progress_subpixel(600), (0, 0));
    }

    #[test]
    fn revealable_rows_start_masked_toggle_cleanly_and_join_focus_ring() {
        let mut spec = sample_spec(false);
        spec.rows = vec![
            ApprovalMetadataRow {
                label: "App".into(),
                value: "synthetic-app".into(),
                masked_value: None,
                monospace: false,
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

        let mut state = DialogUiState::new(&spec, false);
        assert_eq!(state.focused, FocusTarget::Button(ApprovalButtonKind::Deny));
        assert!(!state.is_row_revealed(1));
        assert_eq!(
            spec.rows[1].display_text(state.is_row_revealed(1)),
            "Hidden (1Password account)"
        );
        // Non-revealable row ignores toggle.
        assert!(!state.toggle_row_reveal(0));
        // Revealable row flips between masked and unmasked cleanly.
        assert!(state.toggle_row_reveal(1));
        assert!(state.is_row_revealed(1));
        assert_eq!(
            spec.rows[1].display_text(state.is_row_revealed(1)),
            "synthetic-account-id"
        );
        assert!(state.toggle_row_reveal(1));
        assert!(!state.is_row_revealed(1));
        // ExtendTimeout and RowReveal stay reachable via Tab even while action buttons cool down.
        assert_eq!(
            state.focus_ring_order(),
            vec![FocusTarget::ExtendTimeout, FocusTarget::RowReveal(1)]
        );
        assert_eq!(state.advance_focus(false), FocusTarget::ExtendTimeout);
        assert_eq!(state.advance_focus(false), FocusTarget::RowReveal(1));
    }

    #[test]
    fn extending_timeout_updates_countdown_progress_scale_and_disables_at_cap() {
        let spec = sample_spec(false);
        let mut state = DialogUiState::new(&spec, false);

        // Near timeout (10s left), adding 30s jumps to 40s on the 60s bar (67%).
        state.sync_timeout(10_000_000, true);
        assert_eq!(state.countdown_seconds(), 10);
        assert_eq!(state.progress_subpixel(600), (100, 0));
        state.sync_timeout(40_000_000, true);
        assert_eq!(state.countdown_seconds(), 40);
        assert_eq!(state.progress_subpixel(600), (400, 0));

        // Extending past 60s grows progress_scale_us cleanly so the bar drains from 100% smoothly.
        state.sync_timeout(90_000_000, true);
        assert_eq!(state.countdown_seconds(), 90);
        assert_eq!(state.progress_subpixel(600), (600, 0));
        state.sync_timeout(45_000_000, true);
        assert_eq!(state.countdown_seconds(), 45);
        assert_eq!(state.progress_subpixel(600), (300, 0));

        // Disabling at cap clears hover/press and restores Deny focus.
        state.focused = FocusTarget::ExtendTimeout;
        state.extend_timeout = ExtendTimeoutButtonState::Pressed;
        state.sync_timeout(290_000_000, false);
        assert_eq!(state.countdown_seconds(), 290);
        assert!(!state.extend_timeout.is_enabled());
        assert!(!state.extend_timeout.is_hovered());
        assert!(!state.extend_timeout.is_pressed());
        assert_eq!(state.focused, FocusTarget::Button(ApprovalButtonKind::Deny));
    }
}
