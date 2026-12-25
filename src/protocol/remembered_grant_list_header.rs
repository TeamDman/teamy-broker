use facet::Facet;

/// Bounded frame count sent before streaming individual `RememberedGrantSummary` metadata frames.
#[derive(Facet, Debug, Clone, Copy, PartialEq, Eq)]
pub struct RememberedGrantListHeader {
    pub count: u32,
}
