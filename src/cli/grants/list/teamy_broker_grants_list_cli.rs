use crate::broker::app_request::AppRequest;
use arbitrary::Arbitrary;
use facet::Facet;

#[derive(Facet, Arbitrary, Debug, Default, PartialEq)]
pub struct GrantsListArgs;

impl GrantsListArgs {
    #[must_use]
    pub const fn into_request(self) -> AppRequest {
        AppRequest::GrantsList
    }
}
