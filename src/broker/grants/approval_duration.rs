use crate::protocol::LEASE_MILLIS;
use crate::protocol::MAX_LEASE_MILLIS;
use crate::protocol::MAX_REMEMBER_DURATION_SECS;
use crate::protocol::SensitivityTier;
use std::time::Duration;

const TEN_MINUTES_SECS: u64 = 10 * 60;
const THIRTY_MINUTES_SECS: u64 = 30 * 60;
const ONE_HOUR_SECS: u64 = 60 * 60;
const FOUR_HOURS_SECS: u64 = 4 * ONE_HOUR_SECS;
const TWENTY_FOUR_HOURS_SECS: u64 = 24 * ONE_HOUR_SECS;
const SEVEN_DAYS_SECS: u64 = 7 * TWENTY_FOUR_HOURS_SECS;

/// Explicit consent duration selected during interactive approval.
///
/// Always defaults to [`ApprovalDuration::Once15m`] (a single 15-minute lease for standard secrets,
/// or single-use per-SHA-256 signing approval for code-signing tiers; never remembered).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ApprovalDuration {
    /// Single 15-minute lease (or single-use per-artifact signing); never persisted as remembered consent.
    #[default]
    Once15m,
    /// Bounded 10-minute remembered signing iteration window.
    TenMinutes,
    /// Bounded 30-minute remembered signing iteration window.
    ThirtyMinutes,
    /// Remembered consent for 1 hour (active lease up to 1 hour).
    OneHour,
    /// Remembered consent for 4 hours (active lease up to 4 hours).
    FourHours,
    /// Remembered consent for 24 hours (active lease up to 24 hours).
    TwentyFourHours,
    /// Remembered consent for 7 days (active lease capped at 24 hours; silently re-acquires until 7 days expire).
    SevenDays,
}

impl ApprovalDuration {
    /// Standard-secret approval duration presets in ascending order.
    pub const ALL: [Self; 5] = [
        Self::Once15m,
        Self::OneHour,
        Self::FourHours,
        Self::TwentyFourHours,
        Self::SevenDays,
    ];

    /// Closed set of all wire-recognized approval duration presets across all sensitivity tiers.
    pub const ALL_PRESETS: [Self; 7] = [
        Self::Once15m,
        Self::TenMinutes,
        Self::ThirtyMinutes,
        Self::OneHour,
        Self::FourHours,
        Self::TwentyFourHours,
        Self::SevenDays,
    ];

    /// Tier 2 (`app-code-signing`) closed preset set in ascending order.
    pub const APP_CODE_SIGNING_PRESETS: [Self; 4] = [
        Self::Once15m,
        Self::ThirtyMinutes,
        Self::OneHour,
        Self::FourHours,
    ];

    /// Tier 1 (`privileged-service-update`) closed preset set in ascending order.
    pub const PRIVILEGED_SERVICE_UPDATE_PRESETS: [Self; 3] =
        [Self::Once15m, Self::TenMinutes, Self::ThirtyMinutes];

    /// Local TLS certificate issuance (`local-tls-signing`) is strictly single-use only.
    pub const LOCAL_TLS_PRESETS: [Self; 1] = [Self::Once15m];

    /// Whether this choice persists a remembered consent grant across lease expirations and broker restarts.
    #[must_use]
    pub const fn is_remembered(self) -> bool {
        !matches!(self, Self::Once15m)
    }

    /// Total consent duration in whole seconds.
    #[must_use]
    pub const fn consent_secs(self) -> u64 {
        match self {
            Self::Once15m => LEASE_MILLIS / 1_000,
            Self::TenMinutes => TEN_MINUTES_SECS,
            Self::ThirtyMinutes => THIRTY_MINUTES_SECS,
            Self::OneHour => ONE_HOUR_SECS,
            Self::FourHours => FOUR_HOURS_SECS,
            Self::TwentyFourHours => TWENTY_FOUR_HOURS_SECS,
            Self::SevenDays => SEVEN_DAYS_SECS,
        }
    }

    /// Total consent duration in milliseconds.
    #[must_use]
    pub const fn consent_millis(self) -> u64 {
        self.consent_secs() * 1_000
    }

    /// Total consent duration as a [`Duration`].
    #[must_use]
    pub const fn consent_duration(self) -> Duration {
        Duration::from_secs(self.consent_secs())
    }

    /// Bounded active lease duration in milliseconds (never exceeds [`MAX_LEASE_MILLIS`]).
    #[must_use]
    pub const fn active_lease_millis(self) -> u64 {
        let millis = self.consent_millis();
        if millis > MAX_LEASE_MILLIS {
            MAX_LEASE_MILLIS
        } else {
            millis
        }
    }

    /// Bounded active lease duration (never exceeds 24 hours).
    #[must_use]
    pub const fn active_lease_duration(self) -> Duration {
        Duration::from_millis(self.active_lease_millis())
    }

    /// Short segmented-pill label displayed in the native approval window.
    #[must_use]
    pub const fn pill_label(self) -> &'static str {
        match self {
            Self::Once15m => "15m (once)",
            Self::TenMinutes => "10m",
            Self::ThirtyMinutes => "30m",
            Self::OneHour => "1h",
            Self::FourHours => "4h",
            Self::TwentyFourHours => "24h",
            Self::SevenDays => "7d",
        }
    }

    /// Tier-aware segmented-pill label (`Once` for single-use code signing).
    #[must_use]
    pub const fn pill_label_for_tier(self, tier: SensitivityTier) -> &'static str {
        if tier.is_signing() && matches!(self, Self::Once15m) {
            "Once"
        } else {
            self.pill_label()
        }
    }

    /// Dynamic dialog subtitle explaining the active lease and persistence semantics.
    #[must_use]
    pub const fn subtitle(self) -> &'static str {
        match self {
            Self::Once15m => "15-minute lease from approval. Not remembered.",
            Self::TenMinutes => "Remembered for 10 minutes (revocable anytime).",
            Self::ThirtyMinutes => "Remembered for 30 minutes (revocable anytime).",
            Self::OneHour => {
                "Remembered for 1 hour (active lease up to 1 hour; revocable anytime)."
            }
            Self::FourHours => {
                "Remembered for 4 hours (active lease up to 4 hours; revocable anytime)."
            }
            Self::TwentyFourHours => {
                "Remembered for 24 hours (active lease up to 24 hours; revocable anytime)."
            }
            Self::SevenDays => {
                "Remembered for 7 days (active lease up to 24 hours; revocable anytime)."
            }
        }
    }

    /// Tier-aware dynamic dialog subtitle explaining single-use signing versus bounded iteration windows.
    #[must_use]
    pub const fn subtitle_for_tier(self, tier: SensitivityTier) -> &'static str {
        match (tier, self) {
            (SensitivityTier::AppCodeSigning, Self::Once15m) => {
                "Single-use: signs only this exact artifact SHA-256. Not remembered."
            }
            (SensitivityTier::AppCodeSigning, Self::ThirtyMinutes) => {
                "App signing window remembered for 30 minutes for this target app (revocable anytime)."
            }
            (SensitivityTier::AppCodeSigning, Self::OneHour) => {
                "App signing window remembered for 1 hour for this target app (revocable anytime)."
            }
            (SensitivityTier::AppCodeSigning, Self::FourHours) => {
                "App signing window remembered for 4 hours for this target app (revocable anytime)."
            }
            (SensitivityTier::PrivilegedServiceUpdate, Self::Once15m) => {
                "Single-use: signs only this exact service update SHA-256. Not remembered."
            }
            (SensitivityTier::PrivilegedServiceUpdate, Self::TenMinutes) => {
                "Privileged service update iteration window for 10 minutes (revocable anytime)."
            }
            (SensitivityTier::PrivilegedServiceUpdate, Self::ThirtyMinutes) => {
                "Privileged service update iteration window for 30 minutes (revocable anytime)."
            }
            (SensitivityTier::LocalTlsCertificate, Self::Once15m) => {
                "Single-use: issues one loopback TLS certificate from the Root CA. Not remembered."
            }
            (_, duration) => duration.subtitle(),
        }
    }

    /// Return the closed preset list for `tier`, filtered by `max_secs` and the tier's hard cap.
    ///
    /// Always starts with [`ApprovalDuration::Once15m`].
    #[must_use]
    pub fn available_for_tier(tier: SensitivityTier, max_secs: u64) -> Vec<Self> {
        let capped = max_secs.min(tier.hard_cap_secs());
        let presets: &[Self] = match tier {
            SensitivityTier::StandardSecret => &Self::ALL,
            SensitivityTier::AppCodeSigning => &Self::APP_CODE_SIGNING_PRESETS,
            SensitivityTier::PrivilegedServiceUpdate => &Self::PRIVILEGED_SERVICE_UPDATE_PRESETS,
            SensitivityTier::LocalTlsCertificate => &Self::LOCAL_TLS_PRESETS,
        };
        presets
            .iter()
            .copied()
            .filter(|duration| !duration.is_remembered() || duration.consent_secs() <= capped)
            .collect()
    }

    /// Return the standard-secret presets permitted under `max_remember_secs`, always starting with `Once15m`.
    #[must_use]
    pub fn available_for_cap(max_remember_secs: u64) -> Vec<Self> {
        Self::available_for_tier(SensitivityTier::StandardSecret, max_remember_secs)
    }

    /// Parse an exact consent duration preset in whole seconds across all tiers.
    ///
    /// # Errors
    /// Rejects values that do not match one of the closed duration presets.
    pub fn from_consent_secs(secs: u64) -> eyre::Result<Self> {
        Self::ALL_PRESETS
            .into_iter()
            .find(|duration| duration.consent_secs() == secs)
            .ok_or_else(|| eyre::eyre!("unsupported approval duration"))
    }

    /// Validate that this duration belongs to `tier`'s closed preset set and respects both `max_secs`
    /// and the tier's protocol hard cap.
    ///
    /// # Errors
    /// Rejects presets outside `tier`'s closed set or remembered durations exceeding the effective cap.
    pub fn validate_for_tier(self, tier: SensitivityTier, max_secs: u64) -> eyre::Result<Self> {
        let allowed = Self::available_for_tier(tier, max_secs);
        eyre::ensure!(
            allowed.contains(&self),
            "approval duration is not permitted for sensitivity tier"
        );
        Ok(self)
    }

    /// Validate that this duration respects `max_remember_secs` and the standard-secret protocol hard cap.
    ///
    /// # Errors
    /// Returns an error if a remembered duration exceeds `max_remember_secs`, [`MAX_REMEMBER_DURATION_SECS`],
    /// or is not in the standard-secret preset set.
    pub fn validate_against_cap(self, max_remember_secs: u64) -> eyre::Result<Self> {
        self.validate_for_tier(SensitivityTier::StandardSecret, max_remember_secs)
    }

    /// Validate an explicit duration in seconds against a configured maximum cap.
    ///
    /// # Errors
    /// Rejects zero durations or values exceeding either `max_remember_secs` or [`MAX_REMEMBER_DURATION_SECS`].
    pub fn validate_bounded_secs(secs: u64, max_remember_secs: u64) -> eyre::Result<Duration> {
        let capped = max_remember_secs.min(MAX_REMEMBER_DURATION_SECS);
        eyre::ensure!(
            secs > 0 && secs <= capped,
            "grant duration must be between 1 and {capped} seconds"
        );
        Ok(Duration::from_secs(secs))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_is_once_15m_and_not_remembered() {
        let duration = ApprovalDuration::default();
        assert_eq!(duration, ApprovalDuration::Once15m);
        assert!(!duration.is_remembered());
        assert_eq!(duration.consent_millis(), LEASE_MILLIS);
        assert_eq!(duration.active_lease_millis(), LEASE_MILLIS);
        assert_eq!(duration.pill_label(), "15m (once)");
        assert_eq!(
            duration.pill_label_for_tier(SensitivityTier::PrivilegedServiceUpdate),
            "Once"
        );
        assert_eq!(
            duration.subtitle(),
            "15-minute lease from approval. Not remembered."
        );
    }

    #[test]
    fn seven_day_consent_caps_active_lease_at_twenty_four_hours() {
        assert!(ApprovalDuration::SevenDays.is_remembered());
        assert_eq!(
            ApprovalDuration::SevenDays.consent_secs(),
            MAX_REMEMBER_DURATION_SECS
        );
        assert_eq!(
            ApprovalDuration::SevenDays.active_lease_millis(),
            MAX_LEASE_MILLIS
        );
        assert_eq!(
            ApprovalDuration::FourHours.active_lease_millis(),
            4 * 60 * 60 * 1_000
        );
        assert_eq!(ApprovalDuration::TenMinutes.consent_secs(), 600);
        assert_eq!(ApprovalDuration::TenMinutes.pill_label(), "10m");
        assert_eq!(ApprovalDuration::ThirtyMinutes.consent_secs(), 1_800);
        assert_eq!(ApprovalDuration::ThirtyMinutes.pill_label(), "30m");
    }

    #[test]
    fn available_presets_and_validation_respect_configured_cap() {
        assert_eq!(
            ApprovalDuration::available_for_cap(0),
            vec![ApprovalDuration::Once15m]
        );
        assert_eq!(
            ApprovalDuration::available_for_cap(3_600),
            vec![ApprovalDuration::Once15m, ApprovalDuration::OneHour]
        );
        assert_eq!(
            ApprovalDuration::available_for_cap(14_400),
            vec![
                ApprovalDuration::Once15m,
                ApprovalDuration::OneHour,
                ApprovalDuration::FourHours,
            ]
        );
        assert_eq!(
            ApprovalDuration::available_for_cap(MAX_REMEMBER_DURATION_SECS * 10),
            ApprovalDuration::ALL.to_vec()
        );
        assert_eq!(
            ApprovalDuration::Once15m.validate_against_cap(0).unwrap(),
            ApprovalDuration::Once15m
        );
        let _ = ApprovalDuration::OneHour
            .validate_against_cap(0)
            .unwrap_err();
        let _ = ApprovalDuration::SevenDays
            .validate_against_cap(86_400)
            .unwrap_err();
        assert_eq!(
            ApprovalDuration::validate_bounded_secs(3_600, 14_400).unwrap(),
            Duration::from_secs(3_600)
        );
        let _ = ApprovalDuration::validate_bounded_secs(0, 14_400).unwrap_err();
        let _ = ApprovalDuration::validate_bounded_secs(14_401, 14_400).unwrap_err();
    }

    #[test]
    fn stratified_tiers_enforce_closed_preset_sets_and_hard_caps() {
        // Tier 2: AppCodeSigning hard-capped at 4h, closed set [Once15m, 30m, 1h, 4h].
        assert_eq!(
            ApprovalDuration::available_for_tier(
                SensitivityTier::AppCodeSigning,
                MAX_REMEMBER_DURATION_SECS
            ),
            vec![
                ApprovalDuration::Once15m,
                ApprovalDuration::ThirtyMinutes,
                ApprovalDuration::OneHour,
                ApprovalDuration::FourHours,
            ]
        );
        assert_eq!(
            ApprovalDuration::available_for_tier(SensitivityTier::AppCodeSigning, 3_600),
            vec![
                ApprovalDuration::Once15m,
                ApprovalDuration::ThirtyMinutes,
                ApprovalDuration::OneHour,
            ]
        );
        assert_eq!(
            ApprovalDuration::available_for_tier(SensitivityTier::AppCodeSigning, 0),
            vec![ApprovalDuration::Once15m]
        );
        assert_eq!(
            ApprovalDuration::ThirtyMinutes
                .validate_for_tier(SensitivityTier::AppCodeSigning, 14_400)
                .unwrap(),
            ApprovalDuration::ThirtyMinutes
        );
        let _ = ApprovalDuration::TenMinutes
            .validate_for_tier(SensitivityTier::AppCodeSigning, 14_400)
            .unwrap_err();
        let _ = ApprovalDuration::TwentyFourHours
            .validate_for_tier(SensitivityTier::AppCodeSigning, MAX_REMEMBER_DURATION_SECS)
            .unwrap_err();

        // Tier 1: PrivilegedServiceUpdate hard-capped at 30m, closed set [Once15m, 10m, 30m].
        assert_eq!(
            ApprovalDuration::available_for_tier(
                SensitivityTier::PrivilegedServiceUpdate,
                MAX_REMEMBER_DURATION_SECS
            ),
            vec![
                ApprovalDuration::Once15m,
                ApprovalDuration::TenMinutes,
                ApprovalDuration::ThirtyMinutes,
            ]
        );
        assert_eq!(
            ApprovalDuration::available_for_tier(SensitivityTier::PrivilegedServiceUpdate, 600),
            vec![ApprovalDuration::Once15m, ApprovalDuration::TenMinutes]
        );
        assert_eq!(
            ApprovalDuration::available_for_tier(SensitivityTier::PrivilegedServiceUpdate, 0),
            vec![ApprovalDuration::Once15m]
        );
        assert_eq!(
            ApprovalDuration::TenMinutes
                .validate_for_tier(SensitivityTier::PrivilegedServiceUpdate, 1_800)
                .unwrap(),
            ApprovalDuration::TenMinutes
        );
        let _ = ApprovalDuration::ThirtyMinutes
            .validate_for_tier(SensitivityTier::PrivilegedServiceUpdate, 600)
            .unwrap_err();
        let _ = ApprovalDuration::OneHour
            .validate_for_tier(
                SensitivityTier::PrivilegedServiceUpdate,
                MAX_REMEMBER_DURATION_SECS,
            )
            .unwrap_err();
        let _ = ApprovalDuration::TenMinutes
            .validate_for_tier(SensitivityTier::StandardSecret, MAX_REMEMBER_DURATION_SECS)
            .unwrap_err();
        assert_eq!(
            ApprovalDuration::from_consent_secs(600).unwrap(),
            ApprovalDuration::TenMinutes
        );
        assert_eq!(
            ApprovalDuration::from_consent_secs(1_800).unwrap(),
            ApprovalDuration::ThirtyMinutes
        );
    }

    #[test]
    fn local_tls_tier_is_strictly_single_use() {
        assert_eq!(
            ApprovalDuration::available_for_tier(
                SensitivityTier::LocalTlsCertificate,
                MAX_REMEMBER_DURATION_SECS
            ),
            vec![ApprovalDuration::Once15m]
        );
        assert_eq!(
            ApprovalDuration::Once15m
                .validate_for_tier(SensitivityTier::LocalTlsCertificate, 0)
                .unwrap(),
            ApprovalDuration::Once15m
        );
        for remembered in [
            ApprovalDuration::TenMinutes,
            ApprovalDuration::ThirtyMinutes,
            ApprovalDuration::OneHour,
            ApprovalDuration::FourHours,
            ApprovalDuration::TwentyFourHours,
            ApprovalDuration::SevenDays,
        ] {
            let _ = remembered
                .validate_for_tier(
                    SensitivityTier::LocalTlsCertificate,
                    MAX_REMEMBER_DURATION_SECS,
                )
                .unwrap_err();
        }
    }
}
