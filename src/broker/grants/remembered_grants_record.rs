use super::RememberedGrant;
use crate::protocol::MAX_REMEMBERED_GRANTS;
use facet::Facet;
use std::collections::HashSet;
use std::fmt::Debug;
use std::fmt::Formatter;
use std::fmt::Result as FmtResult;
use uuid::Uuid;

pub(super) const GRANTS_SCHEMA_VERSION: u32 = 1;
pub(super) const MAX_GRANTS_FILE_BYTES: usize = 262_144;

/// Versioned DPAPI-protected envelope persisted in `grants-v1.dpapi`.
#[derive(Facet, Clone)]
#[facet(deny_unknown_fields)]
pub(super) struct RememberedGrantsRecord {
    pub version: u32,
    pub grants: Vec<RememberedGrant>,
}

impl Debug for RememberedGrantsRecord {
    fn fmt(&self, f: &mut Formatter<'_>) -> FmtResult {
        f.write_str("RememberedGrantsRecord([redacted])")
    }
}

impl RememberedGrantsRecord {
    pub fn new(grants: Vec<RememberedGrant>) -> Self {
        Self {
            version: GRANTS_SCHEMA_VERSION,
            grants,
        }
    }

    pub fn validate(&self) -> eyre::Result<()> {
        eyre::ensure!(
            self.version == GRANTS_SCHEMA_VERSION && self.grants.len() <= MAX_REMEMBERED_GRANTS,
            "remembered grants store rejected"
        );
        let mut seen = HashSet::with_capacity(self.grants.len());
        for grant in &self.grants {
            grant.validate()?;
            let parsed = Uuid::parse_str(&grant.id)
                .map_err(|_redacted_error| eyre::eyre!("remembered grants store rejected"))?;
            eyre::ensure!(seen.insert(parsed), "remembered grants store rejected");
        }
        Ok(())
    }
}
