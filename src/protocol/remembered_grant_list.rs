use super::RememberedGrantSummary;
use facet::Facet;

/// Non-secret list of active remembered consent grants returned by `grants list`.
#[derive(Facet, Debug, Default, Clone, PartialEq, Eq)]
pub struct RememberedGrantList {
    pub grants: Vec<RememberedGrantSummary>,
}
