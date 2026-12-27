use super::PreferencesError;
use crate::protocol::MAX_APP_SIGNING_DURATION_SECS;

/// Validated maximum remembered consent duration for Tier 2 app & script signing (`0..=14400`).
///
/// A value of `0` restricts Tier 2 signing to single-use per-SHA-256 approvals.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct MaxAppSigningGrantDurationSeconds(u64);

impl MaxAppSigningGrantDurationSeconds {
    /// Built-in default maximum remembered Tier 2 signing duration (4 hours).
    pub const DEFAULT_SECONDS: u64 = MAX_APP_SIGNING_DURATION_SECS;

    /// Hard upper bound for Tier 2 signing remembered grants (4 hours).
    pub const MAX_SECONDS: u64 = MAX_APP_SIGNING_DURATION_SECS;

    #[must_use]
    pub const fn as_u64(self) -> u64 {
        self.0
    }
}

impl Default for MaxAppSigningGrantDurationSeconds {
    fn default() -> Self {
        Self(Self::DEFAULT_SECONDS)
    }
}

impl TryFrom<u64> for MaxAppSigningGrantDurationSeconds {
    type Error = PreferencesError;

    fn try_from(seconds: u64) -> Result<Self, Self::Error> {
        if seconds <= Self::MAX_SECONDS {
            Ok(Self(seconds))
        } else {
            Err(PreferencesError::MaxAppSigningGrantDurationOutOfRange)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_zero_through_four_hours_and_rejects_above_cap() {
        assert_eq!(
            MaxAppSigningGrantDurationSeconds::default().as_u64(),
            14_400
        );
        assert_eq!(
            MaxAppSigningGrantDurationSeconds::try_from(0)
                .unwrap()
                .as_u64(),
            0
        );
        assert_eq!(
            MaxAppSigningGrantDurationSeconds::try_from(14_400)
                .unwrap()
                .as_u64(),
            14_400
        );
        assert_eq!(
            MaxAppSigningGrantDurationSeconds::try_from(14_401),
            Err(PreferencesError::MaxAppSigningGrantDurationOutOfRange)
        );
    }
}
