use facet::Facet;

/// Origin of the effective approval preferences.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Facet)]
#[facet(rename_all = "kebab-case")]
#[repr(u8)]
pub enum PreferencesSource {
    Default,
    File,
}
