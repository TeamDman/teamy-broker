use crate::broker::app_request::AppRequest;
use crate::broker::grants::GrantRevokeScope;
use arbitrary::Arbitrary;
use facet::Facet;
use figue as args;

#[derive(Facet, Arbitrary, Debug, PartialEq)]
#[facet(rename_all = "kebab-case")]
pub struct GrantsRevokeArgs {
    /// Revoke all active remembered consent grants. Mutually exclusive with --id.
    #[facet(args::named, default)]
    pub all: bool,
    /// Remembered grant UUID returned by `grants list`. Mutually exclusive with --all.
    #[facet(args::named)]
    pub id: Option<String>,
}

impl GrantsRevokeArgs {
    /// # Errors
    /// Requires exactly one of `--all` or `--id <UUID>`, and validates UUID syntax before dispatch.
    pub fn into_request(self) -> eyre::Result<AppRequest> {
        let scope = match (self.all, self.id) {
            (true, None) => GrantRevokeScope::All,
            (false, Some(id)) => GrantRevokeScope::Grant(id.try_into()?),
            _ => return Err(eyre::eyre!("select exactly one of --all or --id")),
        };
        Ok(AppRequest::GrantsRevoke(scope))
    }
}
