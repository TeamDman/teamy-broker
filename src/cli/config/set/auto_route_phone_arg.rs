use arbitrary::Arbitrary;
use facet::Facet;

/// Explicit boolean CLI selector (`true` or `false`) for `--auto-route-phone`.
#[derive(Arbitrary, Facet, Clone, Copy, Debug, PartialEq, Eq)]
#[facet(rename_all = "kebab-case")]
#[repr(u8)]
pub enum AutoRoutePhoneArg {
    True,
    False,
}

impl AutoRoutePhoneArg {
    #[must_use]
    pub const fn as_bool(self) -> bool {
        matches!(self, Self::True)
    }
}
