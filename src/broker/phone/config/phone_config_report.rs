use super::phone_config_values::PhoneConfigValues;
use facet::Facet;
use std::fmt;

/// Effective schema and local runtime readiness; contains no values by default.
#[derive(Facet)]
pub struct PhoneConfigReport {
    pub schema_version: u32,
    pub changed: bool,
    pub java_available: bool,
    pub pairing_runtime_available: bool,
    pub values: Option<PhoneConfigValues>,
    #[facet(default, skip_serializing_if = Option::is_none)]
    pub connection_string: Option<String>,
}

impl fmt::Debug for PhoneConfigReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PhoneConfigReport")
            .field("schema_version", &self.schema_version)
            .field("changed", &self.changed)
            .field("java_available", &self.java_available)
            .field("pairing_runtime_available", &self.pairing_runtime_available)
            .field("values", &self.values)
            .field(
                "connection_string",
                &self.connection_string.as_ref().map(|_| "[redacted]"),
            )
            .finish()
    }
}
