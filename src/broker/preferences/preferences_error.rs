use std::error::Error;
use std::fmt;

/// User preference configuration failures with safe, actionable process-boundary messages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreferencesError {
    RelativeHome,
    CooldownOutOfRange,
    NoSettingsSpecified,
    AccessDenied,
    ReadFailed,
    NoResetTargetSpecified,
    ConflictingResetTargets,
    InvalidPreferences,
    PublicationFailed,
}

impl PreferencesError {
    #[must_use]
    pub const fn message(self) -> &'static str {
        match self {
            Self::RelativeHome => "Application home must be an absolute path",
            Self::CooldownOutOfRange => {
                "Approval and deny cooldowns must be between 0 and 59 seconds"
            }
            Self::NoSettingsSpecified => {
                "Specify at least one preference to update (for example --approve-cooldown-seconds or --deny-cooldown-seconds)"
            }
            Self::AccessDenied => {
                "Access denied reading preferences.json. Check file and directory permissions."
            }
            Self::ReadFailed => {
                "Could not read preferences.json. Check the file path and any file locks."
            }
            Self::NoResetTargetSpecified => {
                "Specify --all or select --approve-cooldown, --deny-cooldown, or both."
            }
            Self::ConflictingResetTargets => "Use --all alone or select individual cooldowns.",
            Self::InvalidPreferences => {
                "Preferences file is invalid or uses an unsupported schema; fix it or run `teamy-broker config reset --all`"
            }
            Self::PublicationFailed => "Preferences could not be saved; previous settings remain",
        }
    }
}

impl fmt::Display for PreferencesError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.message())
    }
}

impl Error for PreferencesError {}
