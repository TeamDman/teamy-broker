use super::RememberedGrant;
use super::remembered_grants_record::MAX_GRANTS_FILE_BYTES;
use super::remembered_grants_record::RememberedGrantsRecord;
use crate::platform::atomic_file::replace_file;
use crate::platform::dpapi;
use crate::protocol::AcquireRequest;
use crate::protocol::MAX_REMEMBERED_GRANTS;
use crate::protocol::RememberedGrantDetail;
use crate::protocol::RememberedGrantSummary;
use crate::protocol::wire;
use eyre::WrapErr;
use std::fmt::Debug;
use std::fmt::Formatter;
use std::fmt::Result as FmtResult;
use std::fs;
use std::fs::File;
use std::fs::OpenOptions;
use std::io::ErrorKind;
use std::io::Read;
use std::io::Write;
use std::path::Path;
use std::path::PathBuf;
use std::str;
use std::sync::Mutex;
use uuid::Uuid;
use zeroize::Zeroizing;

pub const GRANTS_STORE_FILE_NAME: &str = "grants-v1.dpapi";

/// DPAPI-encrypted persistent store for non-secret remembered consent grants.
///
/// Survives broker restarts while never persisting raw credential bytes.
pub struct GrantStore {
    path: Option<PathBuf>,
    grants: Mutex<Vec<RememberedGrant>>,
}

impl Debug for GrantStore {
    fn fmt(&self, f: &mut Formatter<'_>) -> FmtResult {
        f.write_str("GrantStore([redacted])")
    }
}

impl GrantStore {
    /// Ephemeral in-memory store for isolated tests with zero host filesystem side effects.
    #[must_use]
    pub fn in_memory() -> Self {
        Self {
            path: None,
            grants: Mutex::new(Vec::new()),
        }
    }

    /// Open or initialize the per-user DPAPI-protected grant store in `%LOCALAPPDATA%\teamy-broker\grants-v1.dpapi`.
    ///
    /// Automatically prunes expired grants on load.
    ///
    /// # Errors
    /// Returns an error if the local data directory is unavailable or an existing store file is corrupt or oversized.
    pub fn current_user() -> eyre::Result<Self> {
        let path = directories_next::BaseDirs::new()
            .ok_or_else(|| eyre::eyre!("remembered grants store unavailable"))?
            .data_local_dir()
            .join("teamy-broker")
            .join(GRANTS_STORE_FILE_NAME);
        Self::at_path(path)
    }

    /// Open or initialize a DPAPI-protected grant store at an explicit path.
    ///
    /// Automatically prunes expired grants on load.
    ///
    /// # Errors
    /// Returns an error if an existing store file is unreadable, oversized, fails DPAPI unprotection, or has invalid schema/entries.
    pub fn at_path(path: PathBuf) -> eyre::Result<Self> {
        let now = wire::unix_ms()?;
        Self::at_path_at(path, now)
    }

    pub(crate) fn at_path_at(path: PathBuf, now_unix_ms: u64) -> eyre::Result<Self> {
        let loaded = load_from_path(&path)?;
        let (grants, had_file) = match loaded {
            Some(record) => (record.grants, true),
            None => (Vec::new(), false),
        };
        let initial_len = grants.len();
        let active: Vec<RememberedGrant> = grants
            .into_iter()
            .filter(|grant| grant.is_valid_at(now_unix_ms))
            .collect();
        if had_file && active.len() != initial_len {
            save_to_path(&path, &active)?;
        }
        Ok(Self {
            path: Some(path),
            grants: Mutex::new(active),
        })
    }

    /// Find an active remembered grant matching the exact `AcquireRequest` scope, pruning expired grants.
    ///
    /// # Errors
    /// Returns an error if internal state is poisoned or pruning persistence fails.
    pub fn find_matching(
        &self,
        request: &AcquireRequest,
        now_unix_ms: u64,
    ) -> eyre::Result<Option<RememberedGrant>> {
        let mut grants = self
            .grants
            .lock()
            .map_err(|_poisoned| eyre::eyre!("remembered grants store unavailable"))?;
        prune_locked(&mut grants, self.path.as_deref(), now_unix_ms)?;
        let found = grants
            .iter()
            .filter(|grant| grant.request == *request && grant.is_valid_at(now_unix_ms))
            .max_by_key(|grant| grant.expires_unix_ms)
            .cloned();
        Ok(found)
    }

    /// Persist a new remembered grant, replacing any previous grant for the exact same scope.
    ///
    /// # Errors
    /// Rejects invalid/expired grants, capacity overflow, or failed DPAPI/atomic persistence.
    pub fn record(&self, grant: RememberedGrant, now_unix_ms: u64) -> eyre::Result<()> {
        grant.validate()?;
        eyre::ensure!(grant.is_valid_at(now_unix_ms), "remembered grant expired");
        let mut grants = self
            .grants
            .lock()
            .map_err(|_poisoned| eyre::eyre!("remembered grants store unavailable"))?;
        let mut next: Vec<RememberedGrant> = grants
            .iter()
            .filter(|existing| {
                existing.is_valid_at(now_unix_ms) && existing.request != grant.request
            })
            .cloned()
            .collect();
        eyre::ensure!(
            next.len() < MAX_REMEMBERED_GRANTS,
            "remembered grant limit reached; revoke unused grants"
        );
        next.push(grant);
        if let Some(path) = &self.path {
            save_to_path(path, &next)?;
        }
        *grants = next;
        Ok(())
    }

    /// Prune expired grants from memory and disk without touching disk when nothing expired.
    ///
    /// # Errors
    /// Returns an error if internal state is poisoned or pruning persistence fails.
    pub fn prune_expired(&self, now_unix_ms: u64) -> eyre::Result<usize> {
        let mut grants = self
            .grants
            .lock()
            .map_err(|_poisoned| eyre::eyre!("remembered grants store unavailable"))?;
        prune_locked(&mut grants, self.path.as_deref(), now_unix_ms)
    }

    /// Fast in-memory check used before spawning blocking pruning work on maintenance ticks.
    #[must_use]
    pub fn has_expired(&self, now_unix_ms: u64) -> bool {
        self.grants
            .lock()
            .is_ok_and(|grants| grants.iter().any(|grant| !grant.is_valid_at(now_unix_ms)))
    }

    /// Non-blocking count of currently active remembered grants for redacted status snapshots.
    ///
    /// Performs no disk I/O.
    ///
    /// # Errors
    /// Returns an error if internal state is poisoned or the count is unrepresentable.
    pub fn active_count(&self, now_unix_ms: u64) -> eyre::Result<u64> {
        let grants = self
            .grants
            .lock()
            .map_err(|_poisoned| eyre::eyre!("remembered grants store unavailable"))?;
        Ok(u64::try_from(
            grants
                .iter()
                .filter(|grant| grant.is_valid_at(now_unix_ms))
                .count(),
        )?)
    }

    /// List non-secret summaries of all active remembered grants, pruning expired grants first.
    ///
    /// # Errors
    /// Returns an error if internal state is poisoned or pruning persistence fails.
    pub fn list(&self, now_unix_ms: u64) -> eyre::Result<Vec<RememberedGrantSummary>> {
        let mut grants = self
            .grants
            .lock()
            .map_err(|_poisoned| eyre::eyre!("remembered grants store unavailable"))?;
        prune_locked(&mut grants, self.path.as_deref(), now_unix_ms)?;
        let mut summaries: Vec<RememberedGrantSummary> = grants
            .iter()
            .filter(|grant| grant.is_valid_at(now_unix_ms))
            .map(|grant| grant.to_summary(now_unix_ms))
            .collect();
        summaries.sort_by(|left, right| {
            left.expires_unix_ms
                .cmp(&right.expires_unix_ms)
                .then_with(|| left.id.cmp(&right.id))
        });
        Ok(summaries)
    }

    /// Find full non-secret metadata for one active remembered grant by UUID, pruning expired grants first.
    ///
    /// Matches UUID value case-insensitively to align with `revoke`.
    ///
    /// # Errors
    /// Rejects invalid UUID syntax, poisoned state, or failed pruning persistence.
    pub fn find_by_id(
        &self,
        id: &str,
        now_unix_ms: u64,
    ) -> eyre::Result<Option<RememberedGrantDetail>> {
        let wanted = Uuid::parse_str(id)
            .map_err(|_redacted_error| eyre::eyre!("invalid remembered grant ID"))?;
        let mut grants = self
            .grants
            .lock()
            .map_err(|_poisoned| eyre::eyre!("remembered grants store unavailable"))?;
        prune_locked(&mut grants, self.path.as_deref(), now_unix_ms)?;
        Ok(grants
            .iter()
            .find(|grant| {
                grant.is_valid_at(now_unix_ms)
                    && Uuid::parse_str(&grant.id).is_ok_and(|parsed| parsed == wanted)
            })
            .map(|grant| grant.to_detail(now_unix_ms)))
    }

    /// Revoke one remembered grant by UUID, or all active remembered grants when `id` is `None`.
    ///
    /// Returns the exact [`AcquireRequest`] scopes of the revoked active grants so callers can
    /// also retire matching active leases immediately.
    ///
    /// # Errors
    /// Rejects invalid UUIDs or failed atomic persistence.
    pub fn revoke(&self, id: Option<&str>, now_unix_ms: u64) -> eyre::Result<Vec<AcquireRequest>> {
        let target_uuid = id
            .map(|raw| {
                Uuid::parse_str(raw)
                    .map_err(|_redacted_error| eyre::eyre!("invalid remembered grant ID"))
            })
            .transpose()?;
        let mut grants = self
            .grants
            .lock()
            .map_err(|_poisoned| eyre::eyre!("remembered grants store unavailable"))?;
        let mut remaining = Vec::with_capacity(grants.len());
        let mut revoked_requests = Vec::new();
        let mut changed = false;
        for grant in grants.iter() {
            if !grant.is_valid_at(now_unix_ms) {
                changed = true;
                continue;
            }
            let matches_target = match target_uuid {
                None => true,
                Some(wanted) => Uuid::parse_str(&grant.id).is_ok_and(|parsed| parsed == wanted),
            };
            if matches_target {
                revoked_requests.push(grant.request.clone());
                changed = true;
            } else {
                remaining.push(grant.clone());
            }
        }
        if changed {
            if let Some(path) = &self.path {
                save_to_path(path, &remaining)?;
            }
            *grants = remaining;
        }
        Ok(revoked_requests)
    }
}

fn prune_locked(
    grants: &mut Vec<RememberedGrant>,
    path: Option<&Path>,
    now_unix_ms: u64,
) -> eyre::Result<usize> {
    let before = grants.len();
    if grants.iter().all(|grant| grant.is_valid_at(now_unix_ms)) {
        return Ok(0);
    }
    let next: Vec<RememberedGrant> = grants
        .iter()
        .filter(|grant| grant.is_valid_at(now_unix_ms))
        .cloned()
        .collect();
    let removed = before.saturating_sub(next.len());
    if let Some(path) = path {
        save_to_path(path, &next)?;
    }
    *grants = next;
    Ok(removed)
}

fn load_from_path(path: &Path) -> eyre::Result<Option<RememberedGrantsRecord>> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(_redacted_error) => return Err(eyre::eyre!("remembered grants store unavailable")),
    };
    let mut bytes = Vec::new();
    let read_limit = u64::try_from(MAX_GRANTS_FILE_BYTES + 1)?;
    file.take(read_limit).read_to_end(&mut bytes)?;
    eyre::ensure!(
        bytes.len() <= MAX_GRANTS_FILE_BYTES,
        "remembered grants store rejected"
    );
    let plain = dpapi::protect(&bytes, true)?;
    let record: RememberedGrantsRecord = facet_json::from_str(
        str::from_utf8(&plain)
            .map_err(|_redacted_error| eyre::eyre!("remembered grants store rejected"))?,
    )
    .map_err(|_redacted_error| eyre::eyre!("remembered grants store rejected"))?;
    record.validate()?;
    Ok(Some(record))
}

fn save_to_path(path: &Path, grants: &[RememberedGrant]) -> eyre::Result<()> {
    let record = RememberedGrantsRecord::new(grants.to_vec());
    record.validate()?;
    let parent = path
        .parent()
        .ok_or_else(|| eyre::eyre!("remembered grants store unavailable"))?;
    fs::create_dir_all(parent)?;
    let plain = Zeroizing::new(facet_json::to_string(&record)?);
    let encrypted = dpapi::protect(plain.as_bytes(), false)?;
    eyre::ensure!(
        encrypted.len() <= MAX_GRANTS_FILE_BYTES,
        "remembered grants store size limit exceeded"
    );
    let temporary = parent.join(format!("grants-{}.tmp", Uuid::new_v4()));
    let result = (|| {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)?;
        file.write_all(&encrypted)?;
        file.sync_all()?;
        drop(file);
        replace_file(&temporary, path).wrap_err("remembered grants store publication failed")
    })();
    let _ = fs::remove_file(&temporary);
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::broker::grants::ApprovalDuration;
    use crate::protocol::Backend;
    use std::env;
    use std::time::Duration;

    struct TempStoreDir(PathBuf);

    impl TempStoreDir {
        fn new() -> Self {
            let dir = env::temp_dir().join(format!("teamy-broker-grants-{}", Uuid::new_v4()));
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn store_path(&self) -> PathBuf {
            self.0.join(GRANTS_STORE_FILE_NAME)
        }
    }

    impl Drop for TempStoreDir {
        fn drop(&mut self) {
            if let Ok(entries) = fs::read_dir(&self.0) {
                for entry in entries.flatten() {
                    let _ = fs::remove_file(entry.path());
                }
            }
            let _ = fs::remove_dir(&self.0);
        }
    }

    fn sample_request(suffix: &str) -> AcquireRequest {
        AcquireRequest {
            account: "synthetic-account".into(),
            secret_ref: format!("op://Synthetic/Service-{suffix}/credential"),
            purpose: "synthetic grant store test".into(),
            requesting_app: "synthetic-app".into(),
            destination: format!("https://{suffix}.example.invalid"),
            backend: Backend::Memory,
        }
    }

    #[test]
    fn dpapi_roundtrip_encrypts_on_disk_persists_across_reload_and_prunes_expired() {
        let temp = TempStoreDir::new();
        let path = temp.store_path();
        let now = 1_700_000_000_000_u64;

        let store = GrantStore::at_path_at(path.clone(), now).unwrap();
        assert_eq!(store.active_count(now).unwrap(), 0);

        let one_hour =
            RememberedGrant::new(sample_request("one-hour"), ApprovalDuration::OneHour, now)
                .unwrap();
        let four_hours = RememberedGrant::new(
            sample_request("four-hours"),
            ApprovalDuration::FourHours,
            now,
        )
        .unwrap();
        store.record(one_hour.clone(), now).unwrap();
        store.record(four_hours.clone(), now).unwrap();
        assert_eq!(store.active_count(now).unwrap(), 2);

        // On-disk DPAPI file must not expose plaintext metadata.
        let disk_bytes = fs::read(&path).unwrap();
        assert_ne!(disk_bytes, [] as [u8; 0]);
        let lossy = String::from_utf8_lossy(&disk_bytes);
        assert!(!lossy.contains("synthetic-account"));
        assert!(!lossy.contains("op://Synthetic"));
        assert!(!lossy.contains("one-hour.example.invalid"));

        // Reload at the same timestamp recovers both grants cleanly.
        let reloaded = GrantStore::at_path_at(path.clone(), now + 1_000).unwrap();
        assert_eq!(reloaded.active_count(now + 1_000).unwrap(), 2);
        assert_eq!(
            reloaded
                .find_matching(&sample_request("one-hour"), now + 1_000)
                .unwrap()
                .unwrap()
                .id,
            one_hour.id
        );
        assert!(
            reloaded
                .find_matching(&sample_request("unmatched"), now + 1_000)
                .unwrap()
                .is_none()
        );

        // Reload after 1h expires prunes the 1h grant and keeps the 4h grant.
        let after_two_hours = now + 2 * 60 * 60 * 1_000;
        let pruned = GrantStore::at_path_at(path.clone(), after_two_hours).unwrap();
        assert_eq!(pruned.active_count(after_two_hours).unwrap(), 1);
        assert!(
            pruned
                .find_matching(&sample_request("one-hour"), after_two_hours)
                .unwrap()
                .is_none()
        );
        let kept = pruned
            .find_matching(&sample_request("four-hours"), after_two_hours)
            .unwrap()
            .unwrap();
        assert_eq!(kept.id, four_hours.id);
        assert_eq!(
            kept.effective_lease_duration(after_two_hours),
            Some(Duration::from_hours(2))
        );
    }

    #[test]
    fn regrant_replaces_exact_scope_and_revoke_supports_single_and_all() {
        let temp = TempStoreDir::new();
        let path = temp.store_path();
        let now = 1_700_000_000_000_u64;
        let store = GrantStore::at_path_at(path.clone(), now).unwrap();

        let req_a = sample_request("alpha");
        let req_b = sample_request("beta");
        let first_a = RememberedGrant::new(req_a.clone(), ApprovalDuration::OneHour, now).unwrap();
        let second_a =
            RememberedGrant::new(req_a.clone(), ApprovalDuration::FourHours, now + 500).unwrap();
        let grant_b =
            RememberedGrant::new(req_b.clone(), ApprovalDuration::TwentyFourHours, now).unwrap();

        store.record(first_a, now).unwrap();
        store.record(second_a.clone(), now + 500).unwrap();
        store.record(grant_b.clone(), now + 500).unwrap();
        assert_eq!(store.active_count(now + 500).unwrap(), 2);

        // Revoke single grant using uppercase UUID spelling.
        let revoked_one = store
            .revoke(Some(&second_a.id.to_uppercase()), now + 1_000)
            .unwrap();
        assert_eq!(revoked_one, vec![req_a.clone()]);
        assert_eq!(store.active_count(now + 1_000).unwrap(), 1);

        // Revoking an already-removed ID is a safe zero-count no-op.
        let revoked_missing = store.revoke(Some(&second_a.id), now + 1_000).unwrap();
        assert_eq!(revoked_missing, [] as [AcquireRequest; 0]);

        // Revoke all clears the rest and persists to disk.
        let revoked_all = store.revoke(None, now + 1_000).unwrap();
        assert_eq!(revoked_all, vec![req_b]);
        assert_eq!(store.active_count(now + 1_000).unwrap(), 0);

        let reloaded = GrantStore::at_path_at(path, now + 2_000).unwrap();
        assert_eq!(reloaded.active_count(now + 2_000).unwrap(), 0);
    }

    #[test]
    fn corrupt_and_oversized_store_files_fail_closed() {
        let temp = TempStoreDir::new();
        let path = temp.store_path();
        fs::write(&path, b"not-valid-dpapi-ciphertext").unwrap();
        let _ = GrantStore::at_path_at(path.clone(), 1_700_000_000_000).unwrap_err();

        fs::write(&path, vec![0_u8; MAX_GRANTS_FILE_BYTES + 1]).unwrap();
        let _ = GrantStore::at_path_at(path, 1_700_000_000_000).unwrap_err();
    }

    #[test]
    fn once_15m_cannot_be_constructed_as_remembered_grant() {
        let _ = RememberedGrant::new(
            sample_request("once"),
            ApprovalDuration::Once15m,
            1_700_000_000_000,
        )
        .unwrap_err();
    }
}
