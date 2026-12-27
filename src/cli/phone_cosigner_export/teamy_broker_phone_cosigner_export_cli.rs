use arbitrary::Arbitrary;
use facet::Facet;
use figue as args;

#[derive(Facet, Arbitrary, Debug, Default, PartialEq)]
#[facet(rename_all = "kebab-case")]
pub struct PhoneCosignerExportArgs {
    /// Emit machine-readable JSON output (shorthand for `--output-format json`).
    #[facet(args::named, default)]
    pub json: bool,
}
