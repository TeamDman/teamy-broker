use super::PreferencesError;
use crate::protocol::MAX_SERVICE_UPDATE_DURATION_SECS;

/// Validated maximum remembered consent duration for Tier 1 privileged service updates (`0..=1800`).
///
/// A value of `0` restricts Tier 1 signing strictly to single-use per-SHA-256 approvals.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct MaxServiceUpdateGrantDurationSeconds(u64);

impl MaxServiceUpdateGrantDurationSeconds {
    /// Built-in default maximum remembered Tier 1 service-update signing duration (30 minutes).
    pub const DEFAULT_SECONDS: u64 = MAX_SERVICE_UPDATE_DURATION_SECS;

    /// Hard upper bound for Tier 1 service-update signing remembered grants (30 minutes).
    pub const MAX_SECONDS: u64 = MAX_SERVICE_UPDATE_DURATION_SECS;

    #[must_use]
    pub const fn as_u64(self) -> u64 {
        self.0
    }
}

impl Default for MaxServiceUpdateGrantDurationSeconds {
    fn default() -> Self {
        Self(Self::DEFAULT_SECONDS)
    }
}

impl TryFrom<u64> for MaxServiceUpdateGrantDurationSeconds {
    type Error = PreferencesError;

    fn try_from(seconds: u64) -> Result<Self, Self::Error> {
        if seconds <= Self::MAX_SECONDS {
            Ok(Self(seconds))
        } else {
            Err(PreferencesError::MaxServiceUpdateGrantDurationOutOfRange)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_zero_through_thirty_minutes_and_rejects_above_cap() {
        assert_eq!(
            MaxServiceUpdateGrantDurationSeconds::default().as_u64(),
            1_800
        );
        assert_eq!(
            MaxServiceUpdateGrantDurationSeconds::try_from(0)
                .unwrap()
                .as_u64(),
            0
        );
        assert_eq!(
            MaxServiceUpdateGrantDurationSeconds::try_from(1_800)
                .unwrap()
                .as_u64(),
            1_800
        );
        assert_eq!(
            MaxServiceUpdateGrantDurationSeconds::try_from(1_801),
            Err(PreferencesError::MaxServiceUpdateGrantDurationOutOfRange)
        );
    }
}
