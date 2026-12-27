use crate::ui::phone_wizard::PhoneWizardRequest;
use arbitrary::Arbitrary;
use facet::Facet;
use figue as args;
use std::path::PathBuf;

#[derive(Facet, Arbitrary, Debug, Default, PartialEq)]
#[facet(rename_all = "kebab-case")]
pub struct PhoneWizardArgs {
    /// Disable the interactive inline TUI and print a guided status summary instead.
    #[facet(args::named, default)]
    pub no_ui: bool,
    /// Explicit absolute configuration directory; defaults to the application home.
    #[facet(args::named)]
    pub app_home: Option<String>,
}

impl PhoneWizardArgs {
    /// # Errors
    /// Rejects a relative `--app-home` directory.
    pub fn into_request(self) -> eyre::Result<PhoneWizardRequest> {
        PhoneWizardRequest::new(self.no_ui, self.app_home.map(PathBuf::from))
    }
}
