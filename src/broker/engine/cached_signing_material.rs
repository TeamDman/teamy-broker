use crate::protocol::AcquireRequest;
use std::fmt::Debug;
use std::fmt::Formatter;
use std::fmt::Result as FmtResult;
use std::time::Duration;
use std::time::Instant;
use zeroize::Zeroizing;

/// Ephemeral RAM-only signing key material bound to an active remembered signing grant.
///
/// Never persisted to disk; immediately zeroized on drop, expiry, `purge`, `grants revoke`, or restart.
pub(super) struct CachedSigningMaterial {
    pub scope: AcquireRequest,
    pub passphrase_secret_ref: String,
    pub pfx_base64: Zeroizing<Vec<u8>>,
    pub passphrase: Zeroizing<Vec<u8>>,
    pub expires_unix_ms: u64,
    pub deadline: Instant,
}

impl Debug for CachedSigningMaterial {
    fn fmt(&self, f: &mut Formatter<'_>) -> FmtResult {
        f.write_str("CachedSigningMaterial([redacted])")
    }
}

impl CachedSigningMaterial {
    pub(super) fn new(
        scope: AcquireRequest,
        passphrase_secret_ref: String,
        pfx_base64: Zeroizing<Vec<u8>>,
        passphrase: Zeroizing<Vec<u8>>,
        expires_unix_ms: u64,
        tick: Instant,
        duration: Duration,
    ) -> eyre::Result<Self> {
        let deadline = tick
            .checked_add(duration)
            .ok_or_else(|| eyre::eyre!("invalid monotonic deadline"))?;
        Ok(Self {
            scope,
            passphrase_secret_ref,
            pfx_base64,
            passphrase,
            expires_unix_ms,
            deadline,
        })
    }

    #[must_use]
    pub(super) fn valid(&self, now_unix_ms: u64) -> bool {
        now_unix_ms < self.expires_unix_ms && Instant::now() < self.deadline
    }
}
