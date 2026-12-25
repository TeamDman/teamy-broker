use std::fmt;
use uuid::Uuid;

/// A validated remembered grant identity.
#[derive(Clone, PartialEq, Eq)]
pub struct GrantId(String);

impl TryFrom<String> for GrantId {
    type Error = eyre::Report;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        Uuid::parse_str(&value).map_err(|_redacted_error| eyre::eyre!("invalid grant ID"))?;
        Ok(Self(value))
    }
}

impl GrantId {
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    #[must_use]
    pub fn into_string(self) -> String {
        self.0
    }
}

impl fmt::Debug for GrantId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("GrantId([redacted])")
    }
}
