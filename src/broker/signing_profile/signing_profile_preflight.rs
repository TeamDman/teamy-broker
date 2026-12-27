use eyre::WrapErr;
use facet::Facet;
use facet_json::RawJson;

#[derive(Debug, Facet)]
pub(super) struct SigningProfilePreflight {
    #[facet(default = RawJson::new("null"))]
    schema_version: RawJson<'static>,
}

impl SigningProfilePreflight {
    pub(super) fn schema_version(&self) -> eyre::Result<u32> {
        self.schema_version
            .as_str()
            .trim()
            .parse()
            .wrap_err("signing profile requires an integer schema_version")
    }
}
