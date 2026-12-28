use super::preferences_error::PreferencesError;
pub use crate::protocol::APPROVAL_DIALOG_EXTENSION_STEP_SECONDS;
pub use crate::protocol::APPROVAL_DIALOG_MAX_TIMEOUT_SECONDS;
pub use crate::protocol::APPROVAL_DIALOG_TIMEOUT_SECONDS;

/// Validated approval-dialog button cooldown duration in whole seconds.
///
/// Bounded strictly below the 60-second dialog timeout so a button can never be locked out permanently.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct ApprovalCooldownSeconds(u64);

impl ApprovalCooldownSeconds {
    /// Default cooldown before the approve / manual-supply actions become active.
    pub const DEFAULT_APPROVE_SECONDS: u64 = 3;
    /// Default cooldown before the deny button becomes active.
    pub const DEFAULT_DENY_SECONDS: u64 = 1;
    /// Maximum allowed cooldown in whole seconds (strictly below the 60-second dialog timeout).
    pub const MAX_SECONDS: u64 = APPROVAL_DIALOG_TIMEOUT_SECONDS - 1;

    /// Built-in default cooldown for the approve button.
    #[must_use]
    pub const fn default_approve() -> Self {
        Self(Self::DEFAULT_APPROVE_SECONDS)
    }

    /// Built-in default cooldown for the deny button.
    #[must_use]
    pub const fn default_deny() -> Self {
        Self(Self::DEFAULT_DENY_SECONDS)
    }

    /// Cooldown duration in whole seconds.
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0
    }

    /// Cooldown duration in microseconds for high-resolution timer tracking.
    #[must_use]
    pub const fn as_micros(self) -> u64 {
        self.0 * 1_000_000
    }
}

impl TryFrom<u64> for ApprovalCooldownSeconds {
    type Error = eyre::Report;

    fn try_from(value: u64) -> Result<Self, Self::Error> {
        eyre::ensure!(
            value <= Self::MAX_SECONDS,
            PreferencesError::CooldownOutOfRange
        );
        Ok(Self(value))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valid_bounds_preserve_seconds_and_micros() {
        for value in [
            0,
            ApprovalCooldownSeconds::DEFAULT_DENY_SECONDS,
            ApprovalCooldownSeconds::DEFAULT_APPROVE_SECONDS,
            ApprovalCooldownSeconds::MAX_SECONDS,
        ] {
            let cooldown = ApprovalCooldownSeconds::try_from(value).unwrap();
            assert_eq!(cooldown.get(), value);
            assert_eq!(cooldown.as_micros(), value * 1_000_000);
        }
    }

    #[test]
    fn values_at_or_above_dialog_timeout_are_rejected() {
        for invalid in [60, 61, u64::MAX] {
            let error = ApprovalCooldownSeconds::try_from(invalid).unwrap_err();
            assert_eq!(
                error.downcast_ref::<PreferencesError>(),
                Some(&PreferencesError::CooldownOutOfRange)
            );
        }
    }
}
