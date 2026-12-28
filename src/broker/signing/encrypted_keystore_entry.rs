use facet::Facet;
use std::fmt::Debug;
use std::fmt::Formatter;
use std::fmt::Result as FmtResult;
use zeroize::Zeroize;

/// One cached passphrase-encrypted PKCS#12/PFX blob indexed by a digest of `(account, pfx_secret_ref)`.
///
/// Security invariant: stores ONLY the passphrase-encrypted PKCS#12/PFX bytes, NEVER any passphrase.
/// Without the ephemeral passphrase supplied by the operator (via phone approval or desktop 1Password),
/// this entry grants zero signing capability.
#[derive(Facet, Clone)]
pub(super) struct EncryptedKeystoreEntry {
    pub key_sha256: String,
    pub pfx_base64: Vec<u8>,
    pub cached_unix_ms: u64,
}

impl Drop for EncryptedKeystoreEntry {
    fn drop(&mut self) {
        self.pfx_base64.zeroize();
    }
}

impl Debug for EncryptedKeystoreEntry {
    fn fmt(&self, f: &mut Formatter<'_>) -> FmtResult {
        f.write_str("EncryptedKeystoreEntry([encrypted pfx blob redacted])")
    }
}
