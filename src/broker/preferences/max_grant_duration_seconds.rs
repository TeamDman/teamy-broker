use super::PreferencesError;
use crate::protocol::MAX_REMEMBER_DURATION_SECS;

/// Validated maximum remembered consent duration in whole seconds (`0..=604800`).
///
/// A value of `0` disables remembered grants so only one-time 15-minute leases are offered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct MaxGrantDurationSeconds(u64);

impl MaxGrantDurationSeconds {
    /// Built-in default maximum remembered grant duration (7 days).
    pub const DEFAULT_SECONDS: u64 = MAX_REMEMBER_DURATION_SECS;

    /// Hard upper bound for remembered grant durations (7 days).
    pub const MAX_SECONDS: u64 = MAX_REMEMBER_DURATION_SECS;

    #[must_use]
    pub const fn as_u64(self) -> u64 {
        self.0
    }
}

impl Default for MaxGrantDurationSeconds {
    fn default() -> Self {
        Self(Self::DEFAULT_SECONDS)
    }
}

impl TryFrom<u64> for MaxGrantDurationSeconds {
    type Error = PreferencesError;

    fn try_from(seconds: u64) -> Result<Self, Self::Error> {
        if seconds <= Self::MAX_SECONDS {
            Ok(Self(seconds))
        } else {
            Err(PreferencesError::MaxGrantDurationOutOfRange)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_zero_through_seven_days_and_rejects_above_cap() {
        assert_eq!(MaxGrantDurationSeconds::default().as_u64(), 604_800);
        assert_eq!(MaxGrantDurationSeconds::try_from(0).unwrap().as_u64(), 0);
        assert_eq!(
            MaxGrantDurationSeconds::try_from(3_600).unwrap().as_u64(),
            3_600
        );
        assert_eq!(
            MaxGrantDurationSeconds::try_from(MaxGrantDurationSeconds::MAX_SECONDS)
                .unwrap()
                .as_u64(),
            604_800
        );
        assert_eq!(
            MaxGrantDurationSeconds::try_from(MaxGrantDurationSeconds::MAX_SECONDS + 1),
            Err(PreferencesError::MaxGrantDurationOutOfRange)
        );
    }
}
