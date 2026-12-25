use crate::protocol::AcquireRequest;
use crate::protocol::MAX_LEASE_MILLIS;
use std::fmt::Debug;
use std::fmt::Formatter;
use std::fmt::Result as FmtResult;
use std::time::Duration;
use std::time::Instant;
use zeroize::Zeroizing;
/// Lease data intentionally has no reflection, serialization, or secret-bearing Debug.
pub struct Lease {
    pub id: String,
    pub request: AcquireRequest,
    pub expires: u64,
    pub deadline: Instant,
    pub secret: Zeroizing<Vec<u8>>,
}
impl Debug for Lease {
    fn fmt(&self, f: &mut Formatter<'_>) -> FmtResult {
        f.write_str("Lease([redacted])")
    }
}
impl Lease {
    /// Create a bounded active lease with an explicit duration (`1ms..=MAX_LEASE_MILLIS`).
    ///
    /// # Errors
    ///
    /// Returns an error if `duration` is zero, exceeds [`MAX_LEASE_MILLIS`], or overflows wall-clock time.
    pub fn new(
        request: AcquireRequest,
        secret: Zeroizing<Vec<u8>>,
        approved_at: u64,
        approved_tick: Instant,
        duration: Duration,
    ) -> eyre::Result<Self> {
        let millis = u64::try_from(duration.as_millis())
            .map_err(|_overflow| eyre::eyre!("invalid lease duration"))?;
        eyre::ensure!(
            millis > 0 && millis <= MAX_LEASE_MILLIS,
            "lease duration out of bounds"
        );
        Ok(Self {
            id: uuid::Uuid::new_v4().to_string(),
            request,
            secret,
            expires: approved_at
                .checked_add(millis)
                .ok_or_else(|| eyre::eyre!("invalid clock"))?,
            deadline: approved_tick + Duration::from_millis(millis),
        })
    }
    #[must_use]
    pub fn valid(&self, now: u64) -> bool {
        now < self.expires && Instant::now() < self.deadline
    }
}
