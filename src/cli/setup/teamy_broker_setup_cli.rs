use crate::broker::app_request::AppRequest;
use crate::platform::user_setup::SetupError;
use arbitrary::Arbitrary;
use facet::Facet;
use figue::{self as args};
use std::path::PathBuf;

#[derive(Facet, Arbitrary, Debug, PartialEq)]
#[facet(rename_all = "kebab-case")]
pub struct SetupArgs {
    /// Explicit path to 1Password CLI. Default resolves op.exe through PATH.
    #[facet(args::named)]
    pub op_executable: Option<String>,
}

impl SetupArgs {
    /// # Errors
    /// Rejects an empty executable path before starting setup validation.
    pub fn into_request(self) -> eyre::Result<AppRequest> {
        let op_executable = PathBuf::from(self.op_executable.unwrap_or_else(|| "op.exe".into()));
        eyre::ensure!(
            !op_executable.as_os_str().is_empty(),
            SetupError::OpExecutableMissing
        );
        Ok(AppRequest::Setup { op_executable })
    }
}
