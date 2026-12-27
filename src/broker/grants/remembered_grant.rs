use super::ApprovalDuration;
use crate::protocol::AcquireRequest;
use crate::protocol::Backend;
use crate::protocol::MAX_LEASE_MILLIS;
use crate::protocol::RememberedGrantDetail;
use crate::protocol::RememberedGrantSummary;
use crate::protocol::SensitivityTier;
use facet::Facet;
use std::fmt::Debug;
use std::fmt::Formatter;
use std::fmt::Result as FmtResult;
use std::time::Duration;
use uuid::Uuid;
use zeroize::Zeroize;

/// One persisted remembered consent grant bound to an exact [`AcquireRequest`] identity.
///
/// Intentionally stores zero credential bytes; only consent scope and expiry metadata live on disk.
#[derive(Facet, Clone, PartialEq, Eq)]
#[facet(deny_unknown_fields)]
pub struct RememberedGrant {
    pub id: String,
    pub request: AcquireRequest,
    pub created_unix_ms: u64,
    pub expires_unix_ms: u64,
    pub lease_duration_millis: u64,
}

impl Debug for RememberedGrant {
    fn fmt(&self, f: &mut Formatter<'_>) -> FmtResult {
        f.write_str("RememberedGrant([redacted])")
    }
}

impl Drop for RememberedGrant {
    fn drop(&mut self) {
        self.id.zeroize();
        self.request.account.zeroize();
        self.request.secret_ref.zeroize();
        self.request.purpose.zeroize();
        self.request.requesting_app.zeroize();
        self.request.destination.zeroize();
        match &mut self.request.backend {
            Backend::Memory => {}
            Backend::WindowsCredentialManager(target) | Backend::WellKnownFile(target) => {
                target.zeroize();
            }
        }
    }
}

impl RememberedGrant {
    /// Construct a new remembered consent grant from an approved non-once duration.
    ///
    /// # Errors
    /// Rejects invalid requests, non-remembered (`Once15m`) durations, or overflowing timestamps.
    pub fn new(
        request: AcquireRequest,
        duration: ApprovalDuration,
        created_unix_ms: u64,
    ) -> eyre::Result<Self> {
        request.validate()?;
        eyre::ensure!(
            duration.is_remembered(),
            "once-only approval cannot be persisted as a remembered grant"
        );
        let expires_unix_ms = created_unix_ms
            .checked_add(duration.consent_millis())
            .ok_or_else(|| eyre::eyre!("invalid clock"))?;
        let grant = Self {
            id: Uuid::new_v4().to_string(),
            request,
            created_unix_ms,
            expires_unix_ms,
            lease_duration_millis: duration.active_lease_millis(),
        };
        grant.validate()?;
        Ok(grant)
    }

    /// Sensitivity tier derived from the grant's canonical destination scope.
    #[must_use]
    pub fn sensitivity_tier(&self) -> SensitivityTier {
        SensitivityTier::from_grant_destination(&self.request.destination)
    }

    /// Validate persisted grant invariants before trusting a loaded or newly created record.
    ///
    /// # Errors
    /// Rejects invalid UUIDs, invalid scopes, inverted/oversized consent lifetimes, or out-of-bounds lease durations.
    pub fn validate(&self) -> eyre::Result<()> {
        Uuid::parse_str(&self.id)
            .map_err(|_redacted_error| eyre::eyre!("remembered grant rejected"))?;
        self.request.validate()?;
        let lifetime = self
            .expires_unix_ms
            .checked_sub(self.created_unix_ms)
            .ok_or_else(|| eyre::eyre!("remembered grant rejected"))?;
        let tier_cap_ms = self.sensitivity_tier().hard_cap_secs() * 1_000;
        eyre::ensure!(
            lifetime > 0 && lifetime <= tier_cap_ms,
            "remembered grant rejected"
        );
        eyre::ensure!(
            self.lease_duration_millis > 0 && self.lease_duration_millis <= MAX_LEASE_MILLIS,
            "remembered grant rejected"
        );
        Ok(())
    }

    /// Whether this remembered grant is still active at `now_unix_ms`.
    #[must_use]
    pub const fn is_valid_at(&self, now_unix_ms: u64) -> bool {
        now_unix_ms < self.expires_unix_ms
    }

    /// Active lease duration to issue at `now_unix_ms`, bounded by both [`MAX_LEASE_MILLIS`]
    /// and the remaining remembered consent lifetime so a lease never outlives its consent.
    #[must_use]
    pub fn effective_lease_duration(&self, now_unix_ms: u64) -> Option<Duration> {
        let remaining_ms = self.expires_unix_ms.checked_sub(now_unix_ms)?;
        if remaining_ms == 0 {
            return None;
        }
        let bounded = remaining_ms
            .min(self.lease_duration_millis)
            .min(MAX_LEASE_MILLIS);
        (bounded > 0).then(|| Duration::from_millis(bounded))
    }

    /// Build the non-secret wire summary for `grants list`.
    #[must_use]
    pub fn to_summary(&self, now_unix_ms: u64) -> RememberedGrantSummary {
        RememberedGrantSummary {
            id: self.id.clone(),
            requesting_app: self.request.requesting_app.clone(),
            account: self.request.account.clone(),
            secret_ref: self.request.secret_ref.clone(),
            destination: self.request.destination.clone(),
            purpose: self.request.purpose.clone(),
            sensitivity_tier: Some(self.sensitivity_tier()),
            created_unix_ms: self.created_unix_ms,
            expires_unix_ms: self.expires_unix_ms,
            remaining_secs: self
                .expires_unix_ms
                .saturating_sub(now_unix_ms)
                .div_ceil(1_000),
        }
    }

    /// Build the full non-secret metadata record for `grants show`.
    #[must_use]
    pub fn to_detail(&self, now_unix_ms: u64) -> RememberedGrantDetail {
        RememberedGrantDetail {
            id: self.id.clone(),
            requesting_app: self.request.requesting_app.clone(),
            account: self.request.account.clone(),
            secret_ref: self.request.secret_ref.clone(),
            destination: self.request.destination.clone(),
            purpose: self.request.purpose.clone(),
            sensitivity_tier: Some(self.sensitivity_tier()),
            backend: self.request.backend.clone(),
            created_unix_ms: self.created_unix_ms,
            expires_unix_ms: self.expires_unix_ms,
            remaining_secs: self
                .expires_unix_ms
                .saturating_sub(now_unix_ms)
                .div_ceil(1_000),
            lease_duration_millis: self.lease_duration_millis,
        }
    }
}
