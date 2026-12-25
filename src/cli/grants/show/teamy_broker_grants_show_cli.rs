use crate::broker::app_request::AppRequest;
use arbitrary::Arbitrary;
use facet::Facet;
use figue as args;

#[derive(Facet, Arbitrary, Debug, PartialEq)]
#[facet(rename_all = "kebab-case")]
pub struct GrantsShowArgs {
    /// Remembered grant UUID returned by `grants list`.
    #[facet(args::positional)]
    pub id: String,
}

impl GrantsShowArgs {
    /// # Errors
    /// Rejects invalid UUID syntax before IPC dispatch.
    pub fn into_request(self) -> eyre::Result<AppRequest> {
        Ok(AppRequest::GrantsShow(self.id.try_into()?))
    }
}
