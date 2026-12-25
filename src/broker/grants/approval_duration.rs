use crate::protocol::LEASE_MILLIS;
use crate::protocol::MAX_LEASE_MILLIS;
use crate::protocol::MAX_REMEMBER_DURATION_SECS;
use std::time::Duration;

const ONE_HOUR_SECS: u64 = 60 * 60;
const FOUR_HOURS_SECS: u64 = 4 * ONE_HOUR_SECS;
const TWENTY_FOUR_HOURS_SECS: u64 = 24 * ONE_HOUR_SECS;
const SEVEN_DAYS_SECS: u64 = 7 * TWENTY_FOUR_HOURS_SECS;

/// Explicit consent duration selected during interactive approval.
///
/// Always defaults to [`ApprovalDuration::Once15m`] (a single 15-minute lease, not remembered).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ApprovalDuration {
    /// Single 15-minute lease; never persisted as remembered consent.
    #[default]
    Once15m,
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
    /// All supported approval duration presets in ascending order.
    pub const ALL: [Self; 5] = [
        Self::Once15m,
        Self::OneHour,
        Self::FourHours,
        Self::TwentyFourHours,
        Self::SevenDays,
    ];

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
            Self::OneHour => "1h",
            Self::FourHours => "4h",
            Self::TwentyFourHours => "24h",
            Self::SevenDays => "7d",
        }
    }

    /// Dynamic dialog subtitle explaining the active lease and persistence semantics.
    #[must_use]
    pub const fn subtitle(self) -> &'static str {
        match self {
            Self::Once15m => "15-minute lease from approval. Not remembered.",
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

    /// Return the presets permitted under `max_remember_secs`, always starting with `Once15m`.
    #[must_use]
    pub fn available_for_cap(max_remember_secs: u64) -> Vec<Self> {
        let capped = max_remember_secs.min(MAX_REMEMBER_DURATION_SECS);
        Self::ALL
            .into_iter()
            .filter(|duration| !duration.is_remembered() || duration.consent_secs() <= capped)
            .collect()
    }

    /// Parse an exact consent duration preset in whole seconds.
    ///
    /// # Errors
    /// Rejects values that do not match one of the closed duration presets.
    pub fn from_consent_secs(secs: u64) -> eyre::Result<Self> {
        Self::ALL
            .into_iter()
            .find(|duration| duration.consent_secs() == secs)
            .ok_or_else(|| eyre::eyre!("unsupported approval duration"))
    }

    /// Validate that this duration respects `max_remember_secs` and the protocol hard cap.
    ///
    /// # Errors
    /// Returns an error if a remembered duration exceeds `max_remember_secs` or [`MAX_REMEMBER_DURATION_SECS`].
    pub fn validate_against_cap(self, max_remember_secs: u64) -> eyre::Result<Self> {
        if self.is_remembered() {
            let capped = max_remember_secs.min(MAX_REMEMBER_DURATION_SECS);
            eyre::ensure!(
                self.consent_secs() <= capped,
                "remembered grant duration exceeds configured maximum"
            );
        }
        Ok(self)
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
}
