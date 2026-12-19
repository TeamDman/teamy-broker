use super::PreferencesError;

/// Explicit selection of preferences to restore to defaults.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreferencesResetScope {
    All,
    Approve,
    Deny,
}

impl PreferencesResetScope {
    /// # Errors
    /// Requires either all preferences or at least one individual cooldown.
    pub fn from_flags(all: bool, approve: bool, deny: bool) -> Result<Self, PreferencesError> {
        match (all, approve, deny) {
            (true, false, false) | (false, true, true) => Ok(Self::All),
            (false, true, false) => Ok(Self::Approve),
            (false, false, true) => Ok(Self::Deny),
            (false, false, false) => Err(PreferencesError::NoResetTargetSpecified),
            (true, ..) => Err(PreferencesError::ConflictingResetTargets),
        }
    }
}
