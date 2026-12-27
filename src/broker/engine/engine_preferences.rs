use crate::broker::preferences::UserPreferences;
use crate::paths::AppHome;

/// Preference resolution policy for [`super::Engine`].
#[derive(Debug, Clone)]
pub(super) enum EnginePreferences {
    /// Fixed deterministic preferences for isolated unit and contract tests.
    Fixed(UserPreferences),
    /// Reloads live user preferences from the default `AppHome` on every check.
    Live,
    /// Reloads user preferences from an explicit isolated `AppHome`.
    Home(AppHome),
}

impl EnginePreferences {
    #[must_use]
    pub(super) fn resolve(&self) -> UserPreferences {
        match self {
            Self::Fixed(prefs) => *prefs,
            Self::Live => UserPreferences::load_for_dialog(),
            Self::Home(home) => UserPreferences::load_for_dialog_in(home),
        }
    }
}
