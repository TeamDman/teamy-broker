use super::op_display_names::OpDisplayNames;
use facet::Facet;
use std::collections::BTreeMap;

#[derive(Debug, Facet)]
#[facet(deny_unknown_fields)]
pub(super) struct OpDisplayNamesV1 {
    pub schema_version: u32,
    #[facet(default)]
    pub vaults: BTreeMap<String, String>,
    #[facet(default)]
    pub items: BTreeMap<String, String>,
}

impl OpDisplayNamesV1 {
    pub const SCHEMA_VERSION: u32 = 1;

    pub(super) fn into_display_names(self) -> eyre::Result<OpDisplayNames> {
        let names = OpDisplayNames {
            vaults: self.vaults,
            items: self.items,
        };
        names.validate()?;
        Ok(names)
    }
}

impl From<&OpDisplayNames> for OpDisplayNamesV1 {
    fn from(names: &OpDisplayNames) -> Self {
        Self {
            schema_version: Self::SCHEMA_VERSION,
            vaults: names.vaults.clone(),
            items: names.items.clone(),
        }
    }
}
