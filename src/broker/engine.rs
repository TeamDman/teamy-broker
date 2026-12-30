use super::adapter::Adapter;
use super::approval::Approval;
use super::approval_decision::ApprovalDecision;
use super::cancel_guard::CancelGuard;
use super::grant::Grant;
use super::grants::ApprovalDuration;
use super::grants::GrantStore;
use super::grants::RememberedGrant;
use super::lease::Lease;
use super::preferences::APPROVAL_DIALOG_MAX_TIMEOUT_SECONDS;
use super::preferences::UserPreferences;
use super::signing::ArtifactSigner;
use super::signing::CngTlsCertificateIssuer;
use super::signing::EncryptedKeystoreCache;
use super::signing::SignToolArtifactSigner;
use super::signing::TlsCertificateIssuer;
use super::storage::Storage;
use super::work_kind::WorkKind;
use crate::paths::AppHome;
use crate::platform::caller_process_tree::CallerProcessTree;
use crate::protocol::AcquireRequest;
use crate::protocol::ApprovalPreviewDisposition;
use crate::protocol::ApprovalPreviewResult;
use crate::protocol::FailureKind;
use crate::protocol::MAX_SECRET;
use crate::protocol::RememberedGrantDetail;
use crate::protocol::RememberedGrantList;
use crate::protocol::RememberedGrantRevokeResult;
use crate::protocol::Response;
use crate::protocol::SensitivityTier;
use crate::protocol::SignArtifactRequest;
use crate::protocol::SignArtifactResult;
use crate::protocol::SignTlsRequest;
use crate::protocol::SignTlsResult;
use crate::protocol::Status;
use crate::protocol::stop_reason::StopReason;
use crate::protocol::wire;
use std::collections::HashMap;
use std::fmt::Debug;
use std::fmt::Formatter;
use std::fmt::Result as FmtResult;
use std::mem;
use std::sync::Arc;
#[cfg(test)]
use std::sync::Mutex as SyncMutex;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;
use std::time::Duration;
use std::time::Instant;
use tokio::sync::Mutex;
use tokio::sync::OwnedMutexGuard;
use tokio::sync::oneshot;
use tokio::task;
use tokio::time;
mod cached_signing_material;
mod engine_preferences;
mod engine_storage;
mod lease_delivery;
mod lease_publication;
mod storage_task_guard;
mod storage_task_tracker;
use cached_signing_material::CachedSigningMaterial;
use engine_preferences::EnginePreferences;
use engine_storage::EngineStorage;
use lease_publication::LeasePublication;
/// Approval and adapter are injectable. The explicit preview never enters acquisition.
pub struct Engine {
    activity: Arc<super::work_state::WorkState>,
    adapter: Arc<dyn Adapter>,
    approval: Arc<dyn Approval>,
    signer: Arc<dyn ArtifactSigner>,
    tls_issuer: Arc<dyn TlsCertificateIssuer>,
    preferences: EnginePreferences,
    storage: Arc<EngineStorage>,
    grants: Arc<GrantStore>,
    keystore_cache: Arc<EncryptedKeystoreCache>,
    signing_material: Arc<Mutex<Vec<CachedSigningMaterial>>>,
    pub(crate) leases: Arc<Mutex<HashMap<String, Lease>>>,
    #[cfg(test)]
    pub(crate) fixture_controller: SyncMutex<Option<Arc<super::phone::Controller>>>,
    gate: Arc<Mutex<()>>,
    pub stopping: Arc<AtomicBool>,
    pub stop_ready: AtomicBool,
    #[cfg(test)]
    pub(crate) publication_gate: SyncMutex<Option<Arc<super::publication_gate::PublicationGate>>>,
}
impl Debug for Engine {
    fn fmt(&self, f: &mut Formatter<'_>) -> FmtResult {
        f.write_str("Engine([redacted])")
    }
}
impl Engine {
    pub fn new(
        adapter: Arc<dyn Adapter>,
        approval: Arc<dyn Approval>,
        storage: Arc<dyn Storage>,
    ) -> Self {
        let activity = Arc::default();
        let storage = Arc::new(EngineStorage::new(storage, Arc::clone(&activity)));
        Self {
            activity,
            adapter,
            approval,
            signer: Arc::new(SignToolArtifactSigner::default()),
            tls_issuer: Arc::new(CngTlsCertificateIssuer),
            preferences: EnginePreferences::Fixed(UserPreferences::default()),
            leases: Arc::clone(&storage.leases),
            grants: Arc::new(GrantStore::in_memory()),
            keystore_cache: Arc::new(EncryptedKeystoreCache::in_memory()),
            signing_material: Arc::new(Mutex::new(Vec::new())),
            #[cfg(test)]
            fixture_controller: SyncMutex::new(None),
            gate: Arc::new(Mutex::new(())),
            stopping: Arc::clone(&storage.stopping),
            storage,
            stop_ready: AtomicBool::new(false),
            #[cfg(test)]
            publication_gate: SyncMutex::new(None),
        }
    }

    /// Attach an explicit DPAPI-backed or custom remembered-consent store.
    #[must_use]
    pub fn with_grant_store(mut self, grants: Arc<GrantStore>) -> Self {
        self.grants = grants;
        self
    }

    /// Attach an explicit DPAPI-backed or custom encrypted PFX/PKCS#12 keystore cache.
    #[must_use]
    pub fn with_keystore_cache(mut self, cache: Arc<EncryptedKeystoreCache>) -> Self {
        self.keystore_cache = cache;
        self
    }

    /// Attach an explicit artifact signer (production `SignToolArtifactSigner` or offline test double).
    #[must_use]
    pub fn with_artifact_signer(mut self, signer: Arc<dyn ArtifactSigner>) -> Self {
        self.signer = signer;
        self
    }

    /// Attach an explicit local TLS certificate issuer (production `CngTlsCertificateIssuer` or offline test double).
    #[must_use]
    pub fn with_tls_issuer(mut self, tls_issuer: Arc<dyn TlsCertificateIssuer>) -> Self {
        self.tls_issuer = tls_issuer;
        self
    }

    /// Reload live per-user preferences from the resolved `AppHome` on every policy check.
    #[must_use]
    pub fn with_live_preferences(mut self) -> Self {
        self.preferences = EnginePreferences::Live;
        self
    }

    /// Use an explicit fixed preference snapshot (for deterministic offline tests).
    #[must_use]
    pub fn with_preferences(mut self, preferences: UserPreferences) -> Self {
        self.preferences = EnginePreferences::Fixed(preferences);
        self
    }

    /// Load user preferences dynamically from an explicit isolated `AppHome`.
    #[must_use]
    pub fn with_preferences_home(mut self, home: AppHome) -> Self {
        self.preferences = EnginePreferences::Home(home);
        self
    }

    fn effective_preferences(&self) -> UserPreferences {
        self.preferences.resolve()
    }
    /// Acquire an exact-use lease through approval, provider read and owned publication.
    /// # Errors
    /// Rejects invalid requests, denial, cancellation, expiry and provider/storage failures.
    pub async fn acquire(
        &self,
        request: AcquireRequest,
        pid: u32,
        cancel: Arc<AtomicBool>,
    ) -> eyre::Result<Grant> {
        self.acquire_with_caller(request, pid, CallerProcessTree::capture(pid), cancel)
            .await
    }
    /// Acquire an exact-use lease using an ancestry tree captured at request arrival.
    /// # Errors
    /// Rejects invalid requests, denial, cancellation, expiry and provider/storage failures.
    pub async fn acquire_with_caller(
        &self,
        request: AcquireRequest,
        pid: u32,
        caller_tree: CallerProcessTree,
        cancel: Arc<AtomicBool>,
    ) -> eyre::Result<Grant> {
        eyre::ensure!(
            request != super::synthetic_credential_fixture::request(),
            "typed fixture acquisition required"
        );
        self.acquire_inner(request, pid, caller_tree, cancel, None)
            .await
    }
    /// # Errors
    /// Requires one exact live fixture grant; no cache lookup, fallback approval or live provider.
    pub async fn acquire_fixture(
        &self,
        request: AcquireRequest,
        pid: u32,
        cancel: Arc<AtomicBool>,
    ) -> eyre::Result<Grant> {
        self.acquire_fixture_with_caller(request, pid, CallerProcessTree::capture(pid), cancel)
            .await
    }
    /// # Errors
    /// Requires one exact live fixture grant; no cache lookup, fallback approval or live provider.
    pub async fn acquire_fixture_with_caller(
        &self,
        request: AcquireRequest,
        pid: u32,
        caller_tree: CallerProcessTree,
        cancel: Arc<AtomicBool>,
    ) -> eyre::Result<Grant> {
        super::synthetic_credential_fixture::validate(&request)?;
        #[cfg(test)]
        let injected = self
            .fixture_controller
            .lock()
            .map_err(|_redacted| eyre::eyre!("fixture controller unavailable"))?
            .clone();
        #[cfg(test)]
        let controller = match injected {
            Some(value) => value,
            None => super::phone::Controller::resident()?,
        };
        #[cfg(not(test))]
        let controller = super::phone::Controller::resident()?;
        self.acquire_inner(request, pid, caller_tree, cancel, Some(&controller))
            .await
    }
    async fn acquire_inner(
        &self,
        request: AcquireRequest,
        pid: u32,
        caller_tree: CallerProcessTree,
        cancel: Arc<AtomicBool>,
        fixture: Option<&Arc<super::phone::Controller>>,
    ) -> eyre::Result<Grant> {
        request.validate()?;
        eyre::ensure!(
            !SensitivityTier::from_grant_destination(&request.destination).is_signing(),
            FailureKind::RequestFailed
        );
        let request_work = self.activity.request()?;
        let queued = request_work.phase(super::work_kind::WorkKind::Queued);
        let epoch = self.storage.epoch.load(Ordering::SeqCst);
        let gate = Arc::clone(&self.gate).lock_owned().await;
        drop(queued);
        eyre::ensure!(
            !self.stopping.load(Ordering::SeqCst)
                && epoch == self.storage.epoch.load(Ordering::SeqCst)
                && !cancel.load(Ordering::SeqCst),
            "cancelled"
        );
        let fixture_grant = fixture
            .map(|controller| controller.claim_fixture_permission(&request))
            .transpose()?;
        self.expire().await?;
        let now = wire::unix_ms()?;
        if fixture_grant.is_none() {
            if let Some((id, expires, deadline, bytes)) =
                self.find_cached_lease(&request, now).await
            {
                return Ok(Grant {
                    _work: request_work,
                    id,
                    expires,
                    deadline,
                    bytes,
                });
            }
            if let Some(remembered) = self.find_remembered_grant(&request, now).await? {
                return self
                    .acquire_from_remembered_grant(
                        request,
                        remembered,
                        request_work,
                        cancel,
                        epoch,
                        gate,
                    )
                    .await;
            }
        }
        let approved = self
            .resolve_fixture_or_interactive(
                &request,
                pid,
                caller_tree,
                Arc::clone(&cancel),
                &request_work,
                fixture_grant.as_ref(),
            )
            .await?;
        self.ensure_not_cancelled(&approved, &cancel, epoch)?;
        let (decision_duration, should_remember, provenance) =
            approval_policy(&approved, fixture_grant.is_none())?;
        let (bytes, approved_at, tick) = self
            .read_approved(approved, &request, &request_work)
            .await?;
        let (effective_duration, persist_remembered) = effective_grant_policy(
            provenance.as_ref(),
            decision_duration,
            should_remember,
            fixture_grant.is_none(),
        );
        let lease = Lease::new(
            request.clone(),
            bytes,
            approved_at,
            tick,
            effective_duration.active_lease_duration(),
        )?;
        self.ensure_lease_publishable(&lease, &cancel, epoch)?;
        let grant = self
            .publish_lease(
                lease,
                request_work,
                Arc::clone(&cancel),
                epoch,
                provenance,
                gate,
            )
            .await?;
        if persist_remembered {
            self.persist_remembered_grant(request, effective_duration, approved_at, &cancel, epoch)
                .await?;
        }
        Ok(grant)
    }

    fn ensure_not_cancelled(
        &self,
        approved: &ApprovalDecision,
        cancel: &Arc<AtomicBool>,
        epoch: u64,
    ) -> eyre::Result<()> {
        if cancel.load(Ordering::SeqCst)
            || self.stopping.load(Ordering::SeqCst)
            || epoch != self.storage.epoch.load(Ordering::SeqCst)
        {
            if let ApprovalDecision::Shared(shared) = approved {
                shared.resolve(ApprovalPreviewDisposition::Cancelled);
                shared.clear_value();
            }
            return Err(FailureKind::RequestCancelled.into());
        }
        Ok(())
    }

    fn ensure_lease_publishable(
        &self,
        lease: &Lease,
        cancel: &Arc<AtomicBool>,
        epoch: u64,
    ) -> eyre::Result<()> {
        eyre::ensure!(
            lease.valid(wire::unix_ms()?)
                && !cancel.load(Ordering::SeqCst)
                && !self.stopping.load(Ordering::SeqCst)
                && epoch == self.storage.epoch.load(Ordering::SeqCst),
            "lease expired or cancelled"
        );
        Ok(())
    }

    async fn find_cached_lease(
        &self,
        request: &AcquireRequest,
        now: u64,
    ) -> Option<(String, u64, Instant, zeroize::Zeroizing<Vec<u8>>)> {
        let leases = self.leases.lock().await;
        leases
            .values()
            .find(|lease| lease.request == *request && lease.valid(now))
            .map(|lease| {
                (
                    lease.id.clone(),
                    lease.expires,
                    lease.deadline,
                    zeroize::Zeroizing::new(lease.secret.to_vec()),
                )
            })
    }

    async fn find_remembered_grant(
        &self,
        request: &AcquireRequest,
        now: u64,
    ) -> eyre::Result<Option<RememberedGrant>> {
        let grants = Arc::clone(&self.grants);
        let lookup_request = request.clone();
        let matching = task::spawn_blocking(move || grants.find_matching(&lookup_request, now))
            .await
            .map_err(|_join| eyre::eyre!("remembered grants lookup failed"))??;
        Ok(matching.filter(|grant| {
            !grant.sensitivity_tier().is_signing() && grant.effective_lease_duration(now).is_some()
        }))
    }

    async fn find_remembered_signing_grant(
        &self,
        scope: &AcquireRequest,
        now: u64,
    ) -> eyre::Result<Option<RememberedGrant>> {
        let grants = Arc::clone(&self.grants);
        let lookup_request = scope.clone();
        let matching = task::spawn_blocking(move || grants.find_matching(&lookup_request, now))
            .await
            .map_err(|_join| eyre::eyre!("remembered grants lookup failed"))??;
        Ok(matching.filter(|grant| {
            grant.sensitivity_tier().is_signing() && grant.effective_lease_duration(now).is_some()
        }))
    }

    /// Execute a broker-internal Authenticode signing request without exposing raw private key bytes over IPC.
    ///
    /// # Errors
    /// Rejects invalid metadata, `StandardSecret`, denied/timed-out/cancelled approval,
    /// durations outside the tier's closed preset set or configured cap, upstream read failures,
    /// or signer verification failures.
    pub async fn sign_artifact(
        &self,
        request: SignArtifactRequest,
        pid: u32,
        cancel: Arc<AtomicBool>,
    ) -> eyre::Result<SignArtifactResult> {
        self.sign_artifact_with_caller(request, pid, CallerProcessTree::capture(pid), cancel)
            .await
    }

    /// Execute a broker-internal Authenticode signing request using an ancestry tree captured at arrival.
    ///
    /// # Errors
    /// Rejects invalid metadata, `StandardSecret`, denied/timed-out/cancelled approval,
    /// durations outside the tier's closed preset set or configured cap, upstream read failures,
    /// or signer verification failures.
    pub async fn sign_artifact_with_caller(
        &self,
        request: SignArtifactRequest,
        pid: u32,
        caller_tree: CallerProcessTree,
        cancel: Arc<AtomicBool>,
    ) -> eyre::Result<SignArtifactResult> {
        request.validate()?;
        let request_work = self.activity.request()?;
        let queued = request_work.phase(WorkKind::Queued);
        let epoch = self.storage.epoch.load(Ordering::SeqCst);
        let _gate = Arc::clone(&self.gate).lock_owned().await;
        drop(queued);
        eyre::ensure!(
            !self.stopping.load(Ordering::SeqCst)
                && epoch == self.storage.epoch.load(Ordering::SeqCst)
                && !cancel.load(Ordering::SeqCst),
            FailureKind::RequestCancelled
        );
        self.expire().await?;
        let now = wire::unix_ms()?;
        let scope = request.signing_scope_request();

        if let Some(remembered) = self.find_remembered_signing_grant(&scope, now).await? {
            return self
                .sign_with_remembered_grant(
                    request,
                    scope,
                    remembered,
                    &request_work,
                    &cancel,
                    epoch,
                )
                .await;
        }

        let cached_pfx = self.load_cached_encrypted_pfx(&request).await;
        let approved = self
            .resolve_signing_approval(
                &request,
                pid,
                caller_tree,
                cached_pfx.is_some(),
                Arc::clone(&cancel),
                &request_work,
            )
            .await?;
        self.ensure_not_cancelled(&approved, &cancel, epoch)?;

        let (effective_duration, pfx_base64, passphrase) = self
            .resolve_approved_signing_material(
                approved,
                &request,
                cached_pfx,
                &request_work,
                &cancel,
                epoch,
            )
            .await?;
        let output = self
            .signer
            .sign(&request, &pfx_base64, &passphrase)
            .await
            .map_err(|_redacted| FailureKind::RequestFailed)?;

        self.save_cached_encrypted_pfx(&request, &pfx_base64).await;

        let grant_expires_unix_ms = if effective_duration.is_remembered() {
            self.persist_remembered_signing_grant(
                scope,
                &request.passphrase_secret_ref,
                pfx_base64,
                passphrase,
                effective_duration,
                &cancel,
                epoch,
            )
            .await?
        } else {
            // Single-use signing: never cache key material and never persist a remembered grant.
            drop(pfx_base64);
            drop(passphrase);
            None
        };

        Ok(SignArtifactResult {
            signed_sha256: output.signed_sha256,
            signer_thumbprint_sha256: output.signer_thumbprint_sha256,
            signer_subject: output.signer_subject,
            tier: request.tier,
            used_remembered_grant: false,
            grant_expires_unix_ms,
        })
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "Persists remembered signing grant and caches validated signing material in one step"
    )]
    async fn persist_remembered_signing_grant(
        &self,
        scope: AcquireRequest,
        passphrase_secret_ref: &str,
        pfx_base64: zeroize::Zeroizing<Vec<u8>>,
        passphrase: zeroize::Zeroizing<Vec<u8>>,
        effective_duration: ApprovalDuration,
        cancel: &Arc<AtomicBool>,
        epoch: u64,
    ) -> eyre::Result<Option<u64>> {
        if cancel.load(Ordering::SeqCst)
            || self.stopping.load(Ordering::SeqCst)
            || epoch != self.storage.epoch.load(Ordering::SeqCst)
        {
            return Ok(None);
        }
        let approved_at = wire::unix_ms()?;
        let tick = Instant::now();
        let remembered = RememberedGrant::new(scope.clone(), effective_duration, approved_at)?;
        let expires_unix_ms = remembered.expires_unix_ms;
        let grants = Arc::clone(&self.grants);
        let persist_now = wire::unix_ms()?;
        task::spawn_blocking(move || grants.record(remembered, persist_now))
            .await
            .map_err(|_join| FailureKind::CachePublishFailed)?
            .map_err(|_persist| FailureKind::CachePublishFailed)?;
        let cached = CachedSigningMaterial::new(
            scope,
            passphrase_secret_ref.to_owned(),
            pfx_base64,
            passphrase,
            expires_unix_ms,
            tick,
            effective_duration.consent_duration(),
        )?;
        self.cache_signing_material(cached).await;
        Ok(Some(expires_unix_ms))
    }

    async fn sign_with_remembered_grant(
        &self,
        request: SignArtifactRequest,
        scope: AcquireRequest,
        remembered: RememberedGrant,
        request_work: &super::work_guard::WorkGuard,
        cancel: &Arc<AtomicBool>,
        epoch: u64,
    ) -> eyre::Result<SignArtifactResult> {
        let now = wire::unix_ms()?;
        let remaining_duration = remembered
            .effective_lease_duration(now)
            .ok_or(FailureKind::ApprovalTimedOut)?;
        let cached_pair = {
            let entries = self.signing_material.lock().await;
            entries
                .iter()
                .find(|entry| {
                    entry.scope == scope
                        && entry.passphrase_secret_ref == request.passphrase_secret_ref
                        && entry.valid(now)
                        && entry.expires_unix_ms <= remembered.expires_unix_ms
                })
                .map(|entry| {
                    (
                        zeroize::Zeroizing::new(entry.pfx_base64.to_vec()),
                        zeroize::Zeroizing::new(entry.passphrase.to_vec()),
                    )
                })
        };

        let (pfx_base64, passphrase) = if let Some(pair) = cached_pair {
            pair
        } else {
            let (pfx, pass) = self
                .read_signing_material(&request, request_work, cancel, epoch)
                .await?;
            let tick = Instant::now();
            if !cancel.load(Ordering::SeqCst)
                && !self.stopping.load(Ordering::SeqCst)
                && epoch == self.storage.epoch.load(Ordering::SeqCst)
            {
                let cached = CachedSigningMaterial::new(
                    scope,
                    request.passphrase_secret_ref.clone(),
                    zeroize::Zeroizing::new(pfx.to_vec()),
                    zeroize::Zeroizing::new(pass.to_vec()),
                    remembered.expires_unix_ms,
                    tick,
                    remaining_duration,
                )?;
                self.cache_signing_material(cached).await;
            }
            (pfx, pass)
        };

        let output = self
            .signer
            .sign(&request, &pfx_base64, &passphrase)
            .await
            .map_err(|_redacted| FailureKind::RequestFailed)?;
        self.save_cached_encrypted_pfx(&request, &pfx_base64).await;

        Ok(SignArtifactResult {
            signed_sha256: output.signed_sha256,
            signer_thumbprint_sha256: output.signer_thumbprint_sha256,
            signer_subject: output.signer_subject,
            tier: request.tier,
            used_remembered_grant: true,
            grant_expires_unix_ms: Some(remembered.expires_unix_ms),
        })
    }

    async fn read_signing_material(
        &self,
        request: &SignArtifactRequest,
        request_work: &super::work_guard::WorkGuard,
        cancel: &Arc<AtomicBool>,
        epoch: u64,
    ) -> eyre::Result<(zeroize::Zeroizing<Vec<u8>>, zeroize::Zeroizing<Vec<u8>>)> {
        eyre::ensure!(
            !cancel.load(Ordering::SeqCst)
                && !self.stopping.load(Ordering::SeqCst)
                && epoch == self.storage.epoch.load(Ordering::SeqCst),
            FailureKind::RequestCancelled
        );
        let pfx_req = request.pfx_acquire_request();
        let passphrase_req = request.passphrase_acquire_request();
        let pfx_base64 = self.read_upstream(&pfx_req, request_work).await?;
        eyre::ensure!(
            !cancel.load(Ordering::SeqCst)
                && !self.stopping.load(Ordering::SeqCst)
                && epoch == self.storage.epoch.load(Ordering::SeqCst),
            FailureKind::RequestCancelled
        );
        let passphrase = self.read_upstream(&passphrase_req, request_work).await?;
        eyre::ensure!(
            !cancel.load(Ordering::SeqCst)
                && !self.stopping.load(Ordering::SeqCst)
                && epoch == self.storage.epoch.load(Ordering::SeqCst),
            FailureKind::RequestCancelled
        );
        Ok((pfx_base64, passphrase))
    }

    async fn cache_signing_material(&self, entry: CachedSigningMaterial) {
        let mut entries = self.signing_material.lock().await;
        entries.retain(|existing| {
            !(existing.scope == entry.scope
                && existing.passphrase_secret_ref == entry.passphrase_secret_ref)
        });
        entries.push(entry);
    }

    async fn resolve_approved_signing_material(
        &self,
        approved: ApprovalDecision,
        request: &SignArtifactRequest,
        cached_pfx: Option<zeroize::Zeroizing<Vec<u8>>>,
        request_work: &super::work_guard::WorkGuard,
        cancel: &Arc<AtomicBool>,
        epoch: u64,
    ) -> eyre::Result<(
        ApprovalDuration,
        zeroize::Zeroizing<Vec<u8>>,
        zeroize::Zeroizing<Vec<u8>>,
    )> {
        let preferences = self.effective_preferences();
        match approved {
            ApprovalDecision::DesktopRead(duration) => {
                let effective = duration
                    .validate_for_tier(
                        request.tier,
                        preferences.max_grant_duration_for_tier(request.tier),
                    )
                    .map_err(|_redacted| FailureKind::RequestFailed)?;
                let (pfx, pass) = self
                    .read_signing_material(request, request_work, cancel, epoch)
                    .await?;
                Ok((effective, pfx, pass))
            }
            ApprovalDecision::SuppliedSigning {
                passphrase,
                pfx_base64,
                duration,
            } => {
                let effective = duration
                    .validate_for_tier(
                        request.tier,
                        preferences.max_grant_duration_for_tier(request.tier),
                    )
                    .map_err(|_redacted| FailureKind::RequestFailed)?;
                let effective_pfx = pfx_base64
                    .or(cached_pfx)
                    .ok_or(FailureKind::RequestFailed)?;
                eyre::ensure!(
                    !cancel.load(Ordering::SeqCst)
                        && !self.stopping.load(Ordering::SeqCst)
                        && epoch == self.storage.epoch.load(Ordering::SeqCst),
                    FailureKind::RequestCancelled
                );
                Ok((effective, effective_pfx, passphrase))
            }
            ApprovalDecision::Denied => Err(FailureKind::UserDenied.into()),
            ApprovalDecision::Supplied { .. } | ApprovalDecision::Shared(_) => {
                Err(FailureKind::ApprovalUnavailable.into())
            }
        }
    }

    async fn load_cached_encrypted_pfx(
        &self,
        request: &SignArtifactRequest,
    ) -> Option<zeroize::Zeroizing<Vec<u8>>> {
        self.load_cached_encrypted_pfx_by_ref(&request.account, &request.pfx_secret_ref)
            .await
    }

    async fn load_cached_encrypted_pfx_by_ref(
        &self,
        account: &str,
        pfx_ref: &str,
    ) -> Option<zeroize::Zeroizing<Vec<u8>>> {
        let cache = Arc::clone(&self.keystore_cache);
        let account = account.to_owned();
        let pfx_ref = pfx_ref.to_owned();
        if let Ok(Ok(value)) = task::spawn_blocking(move || cache.get(&account, &pfx_ref)).await {
            value
        } else {
            tracing::warn!("Failed to query encrypted PFX cache; falling back to uncached mode");
            None
        }
    }

    async fn save_cached_encrypted_pfx(&self, request: &SignArtifactRequest, pfx_base64: &[u8]) {
        self.save_cached_encrypted_pfx_by_ref(
            &request.account,
            &request.pfx_secret_ref,
            pfx_base64,
        )
        .await;
    }

    async fn save_cached_encrypted_pfx_by_ref(
        &self,
        account: &str,
        pfx_ref: &str,
        pfx_base64: &[u8],
    ) {
        let Ok(now) = wire::unix_ms() else {
            return;
        };
        let cache = Arc::clone(&self.keystore_cache);
        let account = account.to_owned();
        let pfx_ref = pfx_ref.to_owned();
        let bytes = zeroize::Zeroizing::new(pfx_base64.to_vec());
        match task::spawn_blocking(move || cache.put(&account, &pfx_ref, &bytes, now)).await {
            Ok(Ok(())) => {}
            Ok(Err(_)) | Err(_) => {
                tracing::warn!("Failed to refresh encrypted PFX cache; signing still succeeded");
            }
        }
    }

    /// Execute a broker-internal loopback TLS leaf certificate issuance signed by the Root CA.
    ///
    /// Strictly single-use: always requires fresh explicit human approval (never checks or
    /// persists remembered grants), while reusing the DPAPI encrypted PFX cache so repeat renewals
    /// can be approved passphrase-only from the paired phone.
    ///
    /// # Errors
    /// Rejects invalid metadata, denied/timed-out/cancelled approval, any remembered duration,
    /// upstream read failures, CA validation failures, or file-write failures.
    pub async fn sign_tls(
        &self,
        request: SignTlsRequest,
        pid: u32,
        cancel: Arc<AtomicBool>,
    ) -> eyre::Result<SignTlsResult> {
        self.sign_tls_with_caller(request, pid, CallerProcessTree::capture(pid), cancel)
            .await
    }

    /// Execute a broker-internal loopback TLS leaf certificate issuance using an ancestry tree
    /// captured at request arrival.
    ///
    /// # Errors
    /// Rejects invalid metadata, denied/timed-out/cancelled approval, any remembered duration,
    /// upstream read failures, CA validation failures, or file-write failures.
    pub async fn sign_tls_with_caller(
        &self,
        request: SignTlsRequest,
        pid: u32,
        caller_tree: CallerProcessTree,
        cancel: Arc<AtomicBool>,
    ) -> eyre::Result<SignTlsResult> {
        request.validate()?;
        let request_work = self.activity.request()?;
        let queued = request_work.phase(WorkKind::Queued);
        let epoch = self.storage.epoch.load(Ordering::SeqCst);
        let _gate = Arc::clone(&self.gate).lock_owned().await;
        drop(queued);
        eyre::ensure!(
            !self.stopping.load(Ordering::SeqCst)
                && epoch == self.storage.epoch.load(Ordering::SeqCst)
                && !cancel.load(Ordering::SeqCst),
            FailureKind::RequestCancelled
        );
        self.expire().await?;

        let cached_pfx = self
            .load_cached_encrypted_pfx_by_ref(&request.account, &request.ca_pfx_secret_ref)
            .await;
        let approved = self
            .resolve_tls_signing_approval(
                &request,
                pid,
                caller_tree,
                cached_pfx.is_some(),
                Arc::clone(&cancel),
                &request_work,
            )
            .await?;
        self.ensure_not_cancelled(&approved, &cancel, epoch)?;

        let (pfx_base64, passphrase) = self
            .resolve_approved_tls_material(
                approved,
                &request,
                cached_pfx,
                &request_work,
                &cancel,
                epoch,
            )
            .await?;

        let issued = self
            .tls_issuer
            .issue(&request, &pfx_base64, &passphrase)
            .await;
        drop(passphrase);
        let result = match issued {
            Ok(result) => {
                self.save_cached_encrypted_pfx_by_ref(
                    &request.account,
                    &request.ca_pfx_secret_ref,
                    &pfx_base64,
                )
                .await;
                drop(pfx_base64);
                result
            }
            Err(_redacted) => {
                drop(pfx_base64);
                return Err(FailureKind::RequestFailed.into());
            }
        };
        Ok(result)
    }

    async fn read_tls_signing_material(
        &self,
        request: &SignTlsRequest,
        request_work: &super::work_guard::WorkGuard,
        cancel: &Arc<AtomicBool>,
        epoch: u64,
    ) -> eyre::Result<(zeroize::Zeroizing<Vec<u8>>, zeroize::Zeroizing<Vec<u8>>)> {
        eyre::ensure!(
            !cancel.load(Ordering::SeqCst)
                && !self.stopping.load(Ordering::SeqCst)
                && epoch == self.storage.epoch.load(Ordering::SeqCst),
            FailureKind::RequestCancelled
        );
        let pfx_req = request.pfx_acquire_request();
        let passphrase_req = request.passphrase_acquire_request();
        let pfx_base64 = self.read_upstream(&pfx_req, request_work).await?;
        eyre::ensure!(
            !cancel.load(Ordering::SeqCst)
                && !self.stopping.load(Ordering::SeqCst)
                && epoch == self.storage.epoch.load(Ordering::SeqCst),
            FailureKind::RequestCancelled
        );
        let passphrase = self.read_upstream(&passphrase_req, request_work).await?;
        eyre::ensure!(
            !cancel.load(Ordering::SeqCst)
                && !self.stopping.load(Ordering::SeqCst)
                && epoch == self.storage.epoch.load(Ordering::SeqCst),
            FailureKind::RequestCancelled
        );
        Ok((pfx_base64, passphrase))
    }

    async fn resolve_approved_tls_material(
        &self,
        approved: ApprovalDecision,
        request: &SignTlsRequest,
        cached_pfx: Option<zeroize::Zeroizing<Vec<u8>>>,
        request_work: &super::work_guard::WorkGuard,
        cancel: &Arc<AtomicBool>,
        epoch: u64,
    ) -> eyre::Result<(zeroize::Zeroizing<Vec<u8>>, zeroize::Zeroizing<Vec<u8>>)> {
        match approved {
            ApprovalDecision::DesktopRead(duration) => {
                let _ = duration
                    .validate_for_tier(SensitivityTier::LocalTlsCertificate, 0)
                    .map_err(|_redacted| FailureKind::RequestFailed)?;
                self.read_tls_signing_material(request, request_work, cancel, epoch)
                    .await
            }
            ApprovalDecision::SuppliedSigning {
                passphrase,
                pfx_base64,
                duration,
            } => {
                let _ = duration
                    .validate_for_tier(SensitivityTier::LocalTlsCertificate, 0)
                    .map_err(|_redacted| FailureKind::RequestFailed)?;
                let effective_pfx = pfx_base64
                    .or(cached_pfx)
                    .ok_or(FailureKind::RequestFailed)?;
                eyre::ensure!(
                    !cancel.load(Ordering::SeqCst)
                        && !self.stopping.load(Ordering::SeqCst)
                        && epoch == self.storage.epoch.load(Ordering::SeqCst),
                    FailureKind::RequestCancelled
                );
                Ok((effective_pfx, passphrase))
            }
            ApprovalDecision::Denied => Err(FailureKind::UserDenied.into()),
            ApprovalDecision::Supplied { .. } | ApprovalDecision::Shared(_) => {
                Err(FailureKind::ApprovalUnavailable.into())
            }
        }
    }

    async fn resolve_tls_signing_approval(
        &self,
        request: &SignTlsRequest,
        pid: u32,
        caller_tree: CallerProcessTree,
        pfx_cached: bool,
        cancel: Arc<AtomicBool>,
        request_work: &super::work_guard::WorkGuard,
    ) -> eyre::Result<ApprovalDecision> {
        let approved = time::timeout(
            Duration::from_secs(APPROVAL_DIALOG_MAX_TIMEOUT_SECONDS + 5),
            self.approval.tls_signing_decision_with_context(
                request,
                pid,
                caller_tree,
                pfx_cached,
                Arc::clone(&cancel),
                request_work.phase(WorkKind::Approval),
            ),
        )
        .await
        .map_err(|_redacted_error| eyre::Report::new(FailureKind::ApprovalTimedOut))?
        .map_err(|error| {
            eyre::Report::new(
                error
                    .downcast_ref::<FailureKind>()
                    .copied()
                    .unwrap_or(FailureKind::ApprovalUnavailable),
            )
        })?;
        eyre::ensure!(
            !matches!(approved, ApprovalDecision::Denied),
            FailureKind::UserDenied
        );
        Ok(approved)
    }

    async fn resolve_signing_approval(
        &self,
        request: &SignArtifactRequest,
        pid: u32,
        caller_tree: CallerProcessTree,
        pfx_cached: bool,
        cancel: Arc<AtomicBool>,
        request_work: &super::work_guard::WorkGuard,
    ) -> eyre::Result<ApprovalDecision> {
        let approved = time::timeout(
            Duration::from_secs(APPROVAL_DIALOG_MAX_TIMEOUT_SECONDS + 5),
            self.approval.signing_decision_with_context(
                request,
                pid,
                caller_tree,
                pfx_cached,
                Arc::clone(&cancel),
                request_work.phase(WorkKind::Approval),
            ),
        )
        .await
        .map_err(|_redacted_error| eyre::Report::new(FailureKind::ApprovalTimedOut))?
        .map_err(|error| {
            eyre::Report::new(
                error
                    .downcast_ref::<FailureKind>()
                    .copied()
                    .unwrap_or(FailureKind::ApprovalUnavailable),
            )
        })?;
        eyre::ensure!(
            !matches!(approved, ApprovalDecision::Denied),
            FailureKind::UserDenied
        );
        Ok(approved)
    }

    async fn resolve_fixture_or_interactive(
        &self,
        request: &AcquireRequest,
        pid: u32,
        caller_tree: CallerProcessTree,
        cancel: Arc<AtomicBool>,
        request_work: &super::work_guard::WorkGuard,
        fixture_grant: Option<&Arc<super::credential_grant::CredentialGrant>>,
    ) -> eyre::Result<ApprovalDecision> {
        let Some(grant) = fixture_grant else {
            return self
                .resolve_approval(request, pid, caller_tree, cancel, request_work)
                .await;
        };
        let approved = time::timeout(
            Duration::from_secs(APPROVAL_DIALOG_MAX_TIMEOUT_SECONDS + 5),
            self.approval.fixture_decision_with_caller(
                request,
                pid,
                caller_tree,
                cancel,
                request_work.phase(WorkKind::Approval),
                Arc::clone(grant),
            ),
        )
        .await
        .map_err(|_redacted| FailureKind::ApprovalTimedOut)??;
        eyre::ensure!(
            matches!(&approved, ApprovalDecision::Shared(shared) if shared.synthetic_fixture() && shared.bound_to(grant)),
            "bound fixture approval required"
        );
        Ok(approved)
    }

    async fn acquire_from_remembered_grant(
        &self,
        request: AcquireRequest,
        remembered: RememberedGrant,
        request_work: super::work_guard::WorkGuard,
        cancel: Arc<AtomicBool>,
        epoch: u64,
        gate: OwnedMutexGuard<()>,
    ) -> eyre::Result<Grant> {
        eyre::ensure!(
            !cancel.load(Ordering::SeqCst)
                && !self.stopping.load(Ordering::SeqCst)
                && epoch == self.storage.epoch.load(Ordering::SeqCst),
            FailureKind::RequestCancelled
        );
        let bytes = self.read_upstream(&request, &request_work).await?;
        let approved_at = wire::unix_ms()?;
        let tick = Instant::now();
        let lease_duration = remembered
            .effective_lease_duration(approved_at)
            .ok_or(FailureKind::ApprovalTimedOut)?;
        let lease = Lease::new(request, bytes, approved_at, tick, lease_duration)?;
        eyre::ensure!(
            lease.valid(wire::unix_ms()?)
                && !cancel.load(Ordering::SeqCst)
                && !self.stopping.load(Ordering::SeqCst)
                && epoch == self.storage.epoch.load(Ordering::SeqCst),
            "lease expired or cancelled"
        );
        self.publish_lease(lease, request_work, cancel, epoch, None, gate)
            .await
    }

    async fn persist_remembered_grant(
        &self,
        request: AcquireRequest,
        duration: ApprovalDuration,
        approved_at: u64,
        cancel: &Arc<AtomicBool>,
        epoch: u64,
    ) -> eyre::Result<()> {
        if cancel.load(Ordering::SeqCst)
            || self.stopping.load(Ordering::SeqCst)
            || epoch != self.storage.epoch.load(Ordering::SeqCst)
        {
            return Ok(());
        }
        if let Ok(remembered) = RememberedGrant::new(request, duration, approved_at) {
            let grants = Arc::clone(&self.grants);
            let persist_now = wire::unix_ms()?;
            match task::spawn_blocking(move || grants.record(remembered, persist_now)).await {
                Ok(Ok(())) => {}
                Ok(Err(_)) | Err(_) => {
                    tracing::warn!(
                        "Failed to persist remembered consent grant; active lease remains valid"
                    );
                }
            }
        }
        Ok(())
    }
    async fn publish_lease(
        &self,
        lease: Lease,
        request_work: super::work_guard::WorkGuard,
        cancel: Arc<AtomicBool>,
        epoch: u64,
        provenance: Option<Arc<super::shared_preview::SharedPreview>>,
        gate: OwnedMutexGuard<()>,
    ) -> eyre::Result<Grant> {
        let work = request_work.phase(WorkKind::Storage);
        #[cfg(test)]
        let test_gate = self.publication_gate.lock().unwrap().clone();
        #[cfg(test)]
        if let Some(gate) = test_gate {
            gate.ready.notify_one();
            gate.release.notified().await;
        }
        let abandoned = Arc::new(AtomicBool::new(false));
        let _abandoned = CancelGuard(Arc::clone(&abandoned));
        let (finished, completion) = oneshot::channel();
        let publication = LeasePublication {
            state: Arc::clone(&self.storage),
            lease: Some(lease),
            request_work: Some(request_work),
            cancel,
            abandoned,
            epoch,
            provenance,
            _gate: gate,
            _work: work,
            _tracked: self.storage.tasks.begin(),
        };
        task::spawn_blocking(move || publication.run(finished));
        completion
            .await
            .map_err(|_closed| FailureKind::CachePublishFailed)??
            .accept()
            .await
    }
    async fn resolve_approval(
        &self,
        request: &AcquireRequest,
        pid: u32,
        caller_tree: CallerProcessTree,
        cancel: Arc<AtomicBool>,
        request_work: &super::work_guard::WorkGuard,
    ) -> eyre::Result<super::approval_decision::ApprovalDecision> {
        let approved = time::timeout(
            Duration::from_secs(APPROVAL_DIALOG_MAX_TIMEOUT_SECONDS + 5),
            self.approval.decision_with_caller(
                request,
                pid,
                caller_tree,
                Arc::clone(&cancel),
                request_work.phase(super::work_kind::WorkKind::Approval),
            ),
        )
        .await
        .map_err(|_redacted_error| eyre::Report::new(FailureKind::ApprovalTimedOut))?
        .map_err(|error| {
            eyre::Report::new(
                error
                    .downcast_ref::<FailureKind>()
                    .copied()
                    .unwrap_or(FailureKind::ApprovalUnavailable),
            )
        })?;
        eyre::ensure!(
            !matches!(approved, super::approval_decision::ApprovalDecision::Denied),
            FailureKind::UserDenied
        );
        Ok(approved)
    }
    async fn read_approved(
        &self,
        approved: super::approval_decision::ApprovalDecision,
        request: &AcquireRequest,
        request_work: &super::work_guard::WorkGuard,
    ) -> eyre::Result<(zeroize::Zeroizing<Vec<u8>>, u64, Instant)> {
        let mut approved_at = wire::unix_ms()?;
        let mut tick = Instant::now();
        let bytes = match approved {
            ApprovalDecision::DesktopRead(_) => self.read_upstream(request, request_work).await?,
            ApprovalDecision::Shared(shared) => {
                let bytes = super::credential_approvals::resolve(Arc::clone(&shared), async {
                    if shared.synthetic_fixture() {
                        super::synthetic_credential_fixture::read(request)
                    } else {
                        self.read_upstream(request, request_work).await
                    }
                })
                .await?;
                (approved_at, tick) = shared.resolution_time()?;
                bytes
            }
            ApprovalDecision::Supplied { bytes, .. } => {
                eyre::ensure!(
                    !bytes.is_empty() && bytes.len() <= MAX_SECRET,
                    "supplied value rejected"
                );
                bytes
            }
            ApprovalDecision::Denied | ApprovalDecision::SuppliedSigning { .. } => {
                return Err(FailureKind::UserDenied.into());
            }
        };
        Ok((bytes, approved_at, tick))
    }
    async fn read_upstream(
        &self,
        request: &AcquireRequest,
        work: &super::work_guard::WorkGuard,
    ) -> eyre::Result<zeroize::Zeroizing<Vec<u8>>> {
        let _work = work.phase(super::work_kind::WorkKind::Upstream);
        self.adapter
            .read(request)
            .await
            .map_err(|_redacted_error| FailureKind::UpstreamReadFailed.into())
    }
    pub(crate) fn control_work(&self) -> eyre::Result<super::work_guard::WorkGuard> {
        self.activity.request()
    }
    /// Preview only the resident approval UI. No adapter, cache, expiry or storage operation.
    /// # Errors
    /// Fails on busy/stopping state, cancellation, timeout or unavailable preview implementation.
    pub async fn approval_preview(
        &self,
        pid: u32,
        cancel: Arc<AtomicBool>,
    ) -> eyre::Result<ApprovalPreviewResult> {
        self.approval_preview_with_caller(pid, CallerProcessTree::capture(pid), cancel)
            .await
    }
    /// Preview only the resident approval UI using an ancestry tree captured at request arrival.
    /// # Errors
    /// Fails on busy/stopping state, cancellation, timeout or unavailable preview implementation.
    pub async fn approval_preview_with_caller(
        &self,
        pid: u32,
        caller_tree: CallerProcessTree,
        cancel: Arc<AtomicBool>,
    ) -> eyre::Result<ApprovalPreviewResult> {
        let request_work = self.activity.request()?;
        let _gate = self
            .gate
            .try_lock()
            .map_err(|_busy| eyre::Report::new(FailureKind::ShutdownBlocked))?;
        let counts = self.activity.snapshot().counts;
        eyre::ensure!(
            counts[super::work_kind::WorkKind::Approval as usize] == 0
                && counts[super::work_kind::WorkKind::Dialog as usize] == 0,
            FailureKind::ShutdownBlocked
        );
        eyre::ensure!(
            !self.stopping.load(Ordering::SeqCst) && !cancel.load(Ordering::SeqCst),
            FailureKind::RequestCancelled
        );
        let result = time::timeout(
            Duration::from_secs(APPROVAL_DIALOG_MAX_TIMEOUT_SECONDS + 5),
            self.approval.preview_with_caller(
                pid,
                caller_tree,
                Arc::clone(&cancel),
                request_work.phase(super::work_kind::WorkKind::Approval),
            ),
        )
        .await;
        match result {
            Ok(result) => result,
            Err(_timeout) => {
                cancel.store(true, Ordering::SeqCst);
                Err(FailureKind::ApprovalTimedOut.into())
            }
        }
    }
    /// Remove selected leases from visibility and finish their physical cleanup.
    /// Purging all leases also invalidates pending acquisitions and drains their rollback.
    /// # Errors
    /// Reports retained cleanup failures so a later purge can retry them.
    pub async fn purge(&self, id: Option<&str>) -> eyre::Result<()> {
        let _work = self.activity.phase(super::work_kind::WorkKind::Storage);
        if id.is_none() {
            self.storage.epoch.fetch_add(1, Ordering::SeqCst);
            self.signing_material.lock().await.clear();
        }
        let retired = {
            let mut leases = self.leases.lock().await;
            let ids: Vec<_> = leases
                .keys()
                .filter(|key| id.is_none_or(|id| id == key.as_str()))
                .cloned()
                .collect();
            let removed = ids
                .into_iter()
                .filter_map(|id| leases.remove(&id))
                .collect::<Vec<_>>();
            self.storage.start_retirement(removed)
        };
        let _ = retired.await;
        if id.is_none() {
            self.storage.tasks.drain().await;
        }
        self.retry_cleanup().await;
        if id.is_none() {
            self.storage.tasks.drain().await;
        }
        eyre::ensure!(
            self.storage.pending.lock().await.is_empty(),
            "cache cleanup incomplete"
        );
        Ok(())
    }
    /// Retire expired leases and retry failed cleanup without blocking runtime threads.
    /// # Errors
    /// Reports an unavailable wall clock; cleanup failures remain visible in status.
    pub async fn expire(&self) -> eyre::Result<()> {
        let _work = self.activity.phase(super::work_kind::WorkKind::Storage);
        let now = wire::unix_ms()?;
        let retired = {
            let mut leases = self.leases.lock().await;
            let ids: Vec<_> = leases
                .iter()
                .filter(|(_, l)| !l.valid(now))
                .map(|(id, _)| id.clone())
                .collect();
            let expired = ids
                .into_iter()
                .filter_map(|id| leases.remove(&id))
                .collect::<Vec<_>>();
            self.storage.start_retirement(expired)
        };
        let _ = retired.await;
        self.retry_cleanup().await;
        if self.grants.has_expired(now) {
            let grants = Arc::clone(&self.grants);
            let _ = task::spawn_blocking(move || grants.prune_expired(now)).await;
        }
        self.signing_material
            .lock()
            .await
            .retain(|entry| entry.valid(now));
        Ok(())
    }

    /// List active non-secret remembered consent grants.
    ///
    /// # Errors
    /// Returns an error if the wall clock is unavailable or grant store pruning fails.
    pub async fn list_remembered_grants(&self) -> eyre::Result<RememberedGrantList> {
        let now = wire::unix_ms()?;
        let grants = Arc::clone(&self.grants);
        let items = task::spawn_blocking(move || grants.list(now))
            .await
            .map_err(|_join| eyre::eyre!("remembered grants lookup failed"))??;
        Ok(RememberedGrantList { grants: items })
    }

    /// Look up full non-secret metadata for one active remembered grant by UUID.
    ///
    /// # Errors
    /// Returns an error on invalid UUID, wall-clock failure, or grant store pruning failure.
    pub async fn show_remembered_grant(
        &self,
        id: String,
    ) -> eyre::Result<Option<RememberedGrantDetail>> {
        let now = wire::unix_ms()?;
        let grants = Arc::clone(&self.grants);
        task::spawn_blocking(move || grants.find_by_id(&id, now))
            .await
            .map_err(|_join| eyre::eyre!("remembered grant lookup failed"))?
    }

    /// Non-blocking snapshot of redacted `(active_leases, active_remembered_grants)` counts.
    ///
    /// Returns `None` when the lease mutex is contended or the wall clock is unavailable.
    #[must_use]
    pub fn try_redacted_counts(&self) -> Option<(u64, u64)> {
        let now = wire::unix_ms().ok()?;
        let leases = self.leases.try_lock().ok()?;
        let active_leases =
            u64::try_from(leases.values().filter(|lease| lease.valid(now)).count()).ok()?;
        let active_remembered_grants = self.grants.active_count(now).ok()?;
        Some((active_leases, active_remembered_grants))
    }

    /// Revoke one remembered grant by UUID, or all remembered grants when `id` is `None`.
    ///
    /// Also retires any active cached leases matching the revoked grant scopes so revocation
    /// takes effect immediately while leaving unrelated one-time leases intact.
    ///
    /// # Errors
    /// Returns an error on invalid UUID, wall-clock failure, or grant store persistence failure.
    pub async fn revoke_remembered_grants(
        &self,
        id: Option<String>,
    ) -> eyre::Result<RememberedGrantRevokeResult> {
        let _work = self.activity.phase(WorkKind::Storage);
        let now = wire::unix_ms()?;
        let grants = Arc::clone(&self.grants);
        let revoked_requests = task::spawn_blocking(move || grants.revoke(id.as_deref(), now))
            .await
            .map_err(|_join| eyre::eyre!("remembered grants revocation failed"))??;
        let revoked_count = u64::try_from(revoked_requests.len())?;
        if !revoked_requests.is_empty() {
            self.signing_material
                .lock()
                .await
                .retain(|entry| !revoked_requests.contains(&entry.scope));
            let retired = {
                let mut leases = self.leases.lock().await;
                let ids: Vec<_> = leases
                    .iter()
                    .filter(|(_, lease)| revoked_requests.contains(&lease.request))
                    .map(|(lease_id, _)| lease_id.clone())
                    .collect();
                let removed: Vec<_> = ids
                    .into_iter()
                    .filter_map(|lease_id| leases.remove(&lease_id))
                    .collect();
                self.storage.start_retirement(removed)
            };
            let _ = retired.await;
            self.retry_cleanup().await;
        }
        Ok(RememberedGrantRevokeResult { revoked_count })
    }
    async fn retry_cleanup(&self) {
        let retired = {
            let mut pending = self.storage.pending.lock().await;
            self.storage.start_retirement(mem::take(&mut *pending))
        };
        let _ = retired.await;
    }
    /// Report leases and owned work without waiting for native storage operations.
    /// # Errors
    /// Reports an unavailable wall clock or an unrepresentable item count.
    pub async fn status(&self) -> eyre::Result<Status> {
        let leases = self.leases.lock().await;
        let pending = self.storage.pending.lock().await;
        let work = self.activity.snapshot();
        let now = wire::unix_ms()?;
        let active_leases =
            u64::try_from(leases.values().filter(|lease| lease.valid(now)).count())?;
        let active_remembered_grants = self.grants.active_count(now)?;
        let pending_cleanup = u64::try_from(pending.len())?;
        let busy = work.counts.iter().any(|count| *count != 0);
        let mut reasons = Vec::new();
        if busy {
            reasons.push(StopReason::ActiveOperations);
        }
        if active_leases != 0 {
            reasons.push(StopReason::CachedLeases);
        }
        if pending_cleanup != 0 {
            reasons.push(StopReason::PendingCleanup);
        }
        if work.stopping {
            reasons.push(StopReason::AlreadyStopping);
        }
        Ok(Status {
            running: true,
            shutdown_state_available: true,
            active_leases,
            active_remembered_grants,
            cleanup_failures: self.storage.failures.load(Ordering::SeqCst),
            active_requests: work.counts[WorkKind::Request as usize],
            queued_requests: work.counts[WorkKind::Queued as usize],
            active_approvals: work.counts[WorkKind::Approval as usize],
            pending_approvals: work.counts[WorkKind::Approval as usize]
                .saturating_sub(work.counts[WorkKind::Dialog as usize]),
            open_approval_dialogs: work.counts[WorkKind::Dialog as usize],
            upstream_reads: work.counts[WorkKind::Upstream as usize],
            storage_operations: work.counts[WorkKind::Storage as usize],
            pending_cleanup,
            stopping: work.stopping,
            would_interrupt_operations: busy,
            would_discard_cached_leases: active_leases != 0,
            safe_to_stop: reasons.is_empty(),
            stop_reasons: reasons,
        })
    }
    /// Recheck current work and close admission atomically before shutdown.
    /// # Errors
    /// Refuses unsafe shutdown unless force explicitly authorizes interruption and lease discard.
    pub async fn stop(&self, force: bool) -> eyre::Result<()> {
        let leases = self.leases.lock().await;
        let pending = self.storage.pending.lock().await;
        let now = wire::unix_ms()?;
        self.activity.admit_stop(
            force,
            leases.values().any(|lease| lease.valid(now)),
            !pending.is_empty(),
        )?;
        self.stopping.store(true, Ordering::SeqCst);
        drop(pending);
        drop(leases);
        self.shutdown().await
    }
    /// Check an opaque live lease without exposing item or secret data.
    /// # Errors
    ///
    /// Returns an error if the lease expired, was purged, or belongs to a former broker instance.
    pub async fn validate_lease(&self, id: &str) -> eyre::Result<Response> {
        self.expire().await?;
        let leases = self.leases.lock().await;
        let lease = leases
            .get(id)
            .ok_or_else(|| eyre::eyre!("lease unavailable"))?;
        eyre::ensure!(lease.valid(wire::unix_ms()?), "lease expired");
        Ok(Response {
            code: "ok".into(),
            lease_id: Some(lease.id.clone()),
            expires_unix_ms: Some(lease.expires),
            remaining_millis: Some(u64::try_from(
                lease
                    .deadline
                    .saturating_duration_since(Instant::now())
                    .as_millis(),
            )?),
            status: None,
            failure: None,
        })
    }
    /// Stop new grants and drain native publication, rollback and cache cleanup.
    /// # Errors
    ///
    /// Reports incomplete persistent cleanup.
    pub async fn shutdown(&self) -> eyre::Result<()> {
        self.activity.close();
        self.stopping.store(true, Ordering::SeqCst);
        self.purge(None).await
    }
}

fn approval_policy(
    approved: &ApprovalDecision,
    allow_remember: bool,
) -> eyre::Result<(
    ApprovalDuration,
    bool,
    Option<Arc<super::shared_preview::SharedPreview>>,
)> {
    match approved {
        ApprovalDecision::DesktopRead(duration) => {
            Ok((*duration, duration.is_remembered() && allow_remember, None))
        }
        ApprovalDecision::Supplied { duration, .. } => Ok((*duration, false, None)),
        ApprovalDecision::Shared(shared) => {
            Ok((ApprovalDuration::Once15m, false, Some(Arc::clone(shared))))
        }
        ApprovalDecision::Denied => Err(FailureKind::UserDenied.into()),
        ApprovalDecision::SuppliedSigning { .. } => Err(FailureKind::ApprovalUnavailable.into()),
    }
}

fn effective_grant_policy(
    provenance: Option<&Arc<super::shared_preview::SharedPreview>>,
    decision_duration: ApprovalDuration,
    should_remember: bool,
    allow_remember: bool,
) -> (ApprovalDuration, bool) {
    if let Some(shared) = provenance {
        let shared_duration = shared.selected_duration();
        let remember = shared_duration.is_remembered()
            && allow_remember
            && !shared.synthetic_fixture()
            && !shared.was_manually_supplied();
        (shared_duration, remember)
    } else {
        (decision_duration, should_remember)
    }
}

#[cfg(test)]
#[path = "engine_tests.rs"]
pub(crate) mod tests;
