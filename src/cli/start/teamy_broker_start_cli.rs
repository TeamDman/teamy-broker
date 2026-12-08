use crate::broker::app_request::AppRequest;
use crate::platform::user_setup::SetupError;
use arbitrary::Arbitrary;
use facet::Facet;
use figue::{self as args};
use std::path::PathBuf;

#[derive(Facet, Arbitrary, Debug, PartialEq)]
#[facet(rename_all = "kebab-case")]
pub struct StartArgs {
    /// Explicit path to 1Password CLI. Default uses the path recorded during setup.
    #[facet(args::named)]
    pub op_executable: Option<String>,
    /// Start without adding a Windows system tray icon.
    #[facet(args::named, default)]
    pub no_tray: bool,
}

impl StartArgs {
    /// # Errors
    /// Rejects an empty executable path before launching the background daemon.
    pub fn into_request(self) -> eyre::Result<AppRequest> {
        let op_executable = match self.op_executable {
            Some(value) => {
                let path = PathBuf::from(value);
                eyre::ensure!(
                    !path.as_os_str().is_empty(),
                    SetupError::OpExecutableMissing
                );
                Some(path)
            }
            None => None,
        };
        Ok(AppRequest::Start {
            op_executable,
            no_tray: self.no_tray,
        })
    }
}
