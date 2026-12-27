use crate::broker::phone::config::phone_config_action::PhoneConfigAction;
use crate::broker::phone::config::phone_config_request::PhoneConfigRequest;
use arbitrary::Arbitrary;
use facet::Facet;
use figue as args;
use std::path::PathBuf;

#[derive(Facet, Arbitrary, Debug, Default, PartialEq)]
#[facet(rename_all = "kebab-case")]
pub struct PhoneConfigShowArgs {
    /// Explicit absolute configuration directory; defaults to the application home.
    #[facet(args::named)]
    pub app_home: Option<String>,
    /// Include private peer identifiers and the Java path in command output.
    #[facet(args::named, default)]
    pub show_values: bool,
    /// Include the non-secret copyable `teamy-broker-connect://v1?...` URI for Android setup.
    #[facet(args::named, default)]
    pub connection_string: bool,
    /// Emit machine-readable JSON output (shorthand for `--output-format json`).
    #[facet(args::named, default)]
    pub json: bool,
}

impl PhoneConfigShowArgs {
    /// # Errors
    /// Rejects a relative application home.
    pub fn into_request(self) -> eyre::Result<PhoneConfigRequest> {
        PhoneConfigRequest::new(
            self.app_home.map(PathBuf::from),
            PhoneConfigAction::Show {
                show_values: self.show_values,
                connection_string: self.connection_string,
            },
        )
    }
}
