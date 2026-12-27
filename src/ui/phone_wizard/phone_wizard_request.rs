use crate::broker::phone::config::phone_config_error::PhoneConfigError;
use crate::paths::AppHome;
use std::path::PathBuf;

/// Validated launch options for `teamy-broker phone wizard`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhoneWizardRequest {
    pub no_ui: bool,
    pub app_home: Option<AppHome>,
}

impl PhoneWizardRequest {
    /// Validate wizard launch arguments before any I/O or terminal setup.
    ///
    /// # Errors
    /// Rejects a relative `--app-home` path.
    pub fn new(no_ui: bool, app_home: Option<PathBuf>) -> eyre::Result<Self> {
        eyre::ensure!(
            app_home.as_ref().is_none_or(|path| path.is_absolute()),
            PhoneConfigError::RelativeHome
        );
        Ok(Self {
            no_ui,
            app_home: app_home.map(AppHome),
        })
    }
}
