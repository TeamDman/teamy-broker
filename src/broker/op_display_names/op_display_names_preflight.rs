use eyre::WrapErr;
use facet::Facet;
use facet_json::RawJson;

#[derive(Debug, Facet)]
pub(super) struct OpDisplayNamesPreflight {
    #[facet(default = RawJson::new("null"))]
    schema_version: RawJson<'static>,
}

impl OpDisplayNamesPreflight {
    pub(super) fn schema_version(&self) -> eyre::Result<u32> {
        self.schema_version
            .as_str()
            .trim()
            .parse()
            .wrap_err("op display names requires an integer schema_version")
    }
}
