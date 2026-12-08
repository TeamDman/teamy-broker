use crate::broker::app_request::AppRequest;
use arbitrary::Arbitrary;
use facet::Facet;
use figue::{self as args};
use std::path::PathBuf;

#[derive(Facet, Arbitrary, Debug, PartialEq)]
#[facet(rename_all = "kebab-case")]
pub struct ServeArgs {
    /// Explicit path to 1Password CLI. Default resolves op.exe through PATH.
    #[facet(args::named)]
    pub op_executable: Option<String>,
    /// Run without adding a Windows system tray icon.
    #[facet(args::named, default)]
    pub no_tray: bool,
}

impl ServeArgs {
    /// # Errors
    /// Rejects an empty executable path before starting the daemon.
    pub fn into_request(self) -> eyre::Result<AppRequest> {
        let op_executable = match self.op_executable {
            Some(value) => {
                let path = PathBuf::from(value);
                eyre::ensure!(!path.as_os_str().is_empty(), "provider executable required");
                Some(path)
            }
            None => None,
        };
        Ok(AppRequest::Serve {
            op_executable,
            no_tray: self.no_tray,
        })
    }
}
