use super::encrypted_keystore_entry::EncryptedKeystoreEntry;
use facet::Facet;
use std::fmt::Debug;
use std::fmt::Formatter;
use std::fmt::Result as FmtResult;

/// Versioned schema v1 envelope persisted inside `signing-pfx-cache-v1.dpapi`.
#[derive(Facet, Clone)]
pub(super) struct EncryptedKeystoreStoreRecord {
    pub schema_version: u32,
    pub entries: Vec<EncryptedKeystoreEntry>,
}

impl EncryptedKeystoreStoreRecord {
    pub const SCHEMA_VERSION: u32 = 1;
}

impl Debug for EncryptedKeystoreStoreRecord {
    fn fmt(&self, f: &mut Formatter<'_>) -> FmtResult {
        f.debug_struct("EncryptedKeystoreStoreRecord")
            .field("schema_version", &self.schema_version)
            .field("entries", &self.entries.len())
            .finish()
    }
}
