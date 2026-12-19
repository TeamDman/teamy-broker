use eyre::WrapErr;
use facet::Facet;
use facet_json::RawJson;

/// Preflight document inspecting only `schema_version` before full decoding.
#[derive(Debug, Facet)]
pub(super) struct UserPreferencesPreflight {
    #[facet(default = RawJson::new("null"))]
    schema_version: RawJson<'static>,
}

impl UserPreferencesPreflight {
    pub fn schema_version(&self) -> eyre::Result<u32> {
        self.schema_version
            .as_str()
            .trim()
            .parse()
            .wrap_err("preferences schema_version must be an unsigned integer")
    }
}
