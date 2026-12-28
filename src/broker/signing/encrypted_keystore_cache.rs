use super::encrypted_keystore_entry::EncryptedKeystoreEntry;
use super::encrypted_keystore_store_record::EncryptedKeystoreStoreRecord;
use crate::platform::atomic_file::replace_file;
use crate::platform::dpapi;
use crate::protocol::MAX_SIGNING_PFX_BASE64;
use sha2::Digest;
use sha2::Sha256;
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

pub const ENCRYPTED_KEYSTORE_CACHE_FILE_NAME: &str = "signing-pfx-cache-v1.dpapi";
const MAX_CACHED_KEYSTORES: usize = 16;
const MAX_STORE_FILE_BYTES: usize = 512 * 1024;

#[derive(Debug)]
enum Backing {
    InMemory,
    DpapiFile(PathBuf),
}

/// Per-user DPAPI-protected cache of passphrase-encrypted PKCS#12/PFX signing blobs.
///
/// # Security invariant
/// - Stores ONLY the passphrase-encrypted PKCS#12/PFX base64 bytes, NEVER any passphrase or
///   unencrypted private key material.
/// - Without the ephemeral passphrase supplied by the operator on each approval (from the paired
///   Android phone's mobile 1Password or desktop 1Password), a cached blob grants zero signing
///   capability.
/// - Allows away-from-desktop phone signing (`sign` and `sign-apk`) to prompt only for the short
///   passphrase once the encrypted PFX has been staged from a prior successful desktop or phone sign.
pub struct EncryptedKeystoreCache {
    backing: Backing,
    entries: Mutex<Vec<EncryptedKeystoreEntry>>,
}

impl Debug for EncryptedKeystoreCache {
    fn fmt(&self, f: &mut Formatter<'_>) -> FmtResult {
        f.write_str("EncryptedKeystoreCache([encrypted pfx blobs redacted])")
    }
}

impl EncryptedKeystoreCache {
    /// Ephemeral in-memory cache for offline tests (performs zero disk I/O).
    #[must_use]
    pub const fn in_memory() -> Self {
        Self {
            backing: Backing::InMemory,
            entries: Mutex::new(Vec::new()),
        }
    }

    /// Current-user DPAPI-backed cache at `%LOCALAPPDATA%\teamy-broker\signing-pfx-cache-v1.dpapi`.
    ///
    /// # Errors
    /// Fails if the user's local data directory is unavailable or an existing cache file is corrupt.
    pub fn current_user() -> eyre::Result<Self> {
        let path = directories_next::BaseDirs::new()
            .ok_or_else(|| eyre::eyre!("encrypted keystore cache directory unavailable"))?
            .data_local_dir()
            .join("teamy-broker")
            .join(ENCRYPTED_KEYSTORE_CACHE_FILE_NAME);
        Self::at_path(path)
    }

    /// Load or initialize a DPAPI-backed encrypted keystore cache at an explicit file path.
    ///
    /// # Errors
    /// Rejects corrupt, tampered, oversized, or unsupported-schema cache files.
    pub fn at_path(path: PathBuf) -> eyre::Result<Self> {
        let entries = load_dpapi_file(&path)?;
        Ok(Self {
            backing: Backing::DpapiFile(path),
            entries: Mutex::new(entries),
        })
    }

    /// Look up the cached passphrase-encrypted PFX base64 blob for `(account, pfx_secret_ref)`.
    ///
    /// # Errors
    /// Returns an error if the internal lock is poisoned.
    pub fn get(
        &self,
        account: &str,
        pfx_secret_ref: &str,
    ) -> eyre::Result<Option<Zeroizing<Vec<u8>>>> {
        let key = cache_key_sha256(account, pfx_secret_ref);
        let guard = self
            .entries
            .lock()
            .map_err(|_poisoned| eyre::eyre!("encrypted keystore cache unavailable"))?;
        Ok(guard
            .iter()
            .find(|entry| entry.key_sha256 == key)
            .map(|entry| Zeroizing::new(entry.pfx_base64.clone())))
    }

    /// Store or refresh the passphrase-encrypted PFX base64 blob for `(account, pfx_secret_ref)`.
    ///
    /// Callers should invoke this ONLY after signing with the blob succeeds so invalid blobs are
    /// never persisted.
    ///
    /// # Errors
    /// Rejects empty or oversized blobs, or DPAPI/filesystem persistence failures.
    pub fn put(
        &self,
        account: &str,
        pfx_secret_ref: &str,
        pfx_base64: &[u8],
        now_unix_ms: u64,
    ) -> eyre::Result<()> {
        eyre::ensure!(
            !pfx_base64.is_empty() && pfx_base64.len() <= MAX_SIGNING_PFX_BASE64,
            "encrypted keystore blob size out of bounds"
        );
        let key = cache_key_sha256(account, pfx_secret_ref);
        let mut guard = self
            .entries
            .lock()
            .map_err(|_poisoned| eyre::eyre!("encrypted keystore cache unavailable"))?;
        if guard
            .iter()
            .any(|entry| entry.key_sha256 == key && entry.pfx_base64 == pfx_base64)
        {
            return Ok(());
        }
        let mut next = guard.clone();
        next.retain(|entry| entry.key_sha256 != key);
        next.push(EncryptedKeystoreEntry {
            key_sha256: key,
            pfx_base64: pfx_base64.to_vec(),
            cached_unix_ms: now_unix_ms,
        });
        if next.len() > MAX_CACHED_KEYSTORES {
            next.sort_by_key(|entry| entry.cached_unix_ms);
            let excess = next.len() - MAX_CACHED_KEYSTORES;
            next.drain(0..excess);
        }
        if let Backing::DpapiFile(path) = &self.backing {
            save_dpapi_file(path, &next)?;
        }
        *guard = next;
        Ok(())
    }

    /// Clear all cached encrypted PFX blobs from memory and disk.
    ///
    /// # Errors
    /// Returns filesystem errors other than `NotFound`.
    pub fn clear(&self) -> eyre::Result<()> {
        let mut guard = self
            .entries
            .lock()
            .map_err(|_poisoned| eyre::eyre!("encrypted keystore cache unavailable"))?;
        if let Backing::DpapiFile(path) = &self.backing {
            match fs::remove_file(path) {
                Ok(()) => {}
                Err(error) if error.kind() == ErrorKind::NotFound => {}
                Err(error) => return Err(error.into()),
            }
        }
        guard.clear();
        Ok(())
    }
}

fn cache_key_sha256(account: &str, pfx_secret_ref: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(account.as_bytes());
    hasher.update([0_u8]);
    hasher.update(pfx_secret_ref.as_bytes());
    format!("{:x}", hasher.finalize())
}

fn load_dpapi_file(path: &Path) -> eyre::Result<Vec<EncryptedKeystoreEntry>> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(_redacted) => return Err(eyre::eyre!("encrypted keystore cache unavailable")),
    };
    let mut bytes = Vec::new();
    file.take(u64::try_from(MAX_STORE_FILE_BYTES + 1)?)
        .read_to_end(&mut bytes)?;
    eyre::ensure!(
        bytes.len() <= MAX_STORE_FILE_BYTES,
        "encrypted keystore cache rejected"
    );
    let plain = dpapi::protect(&bytes, true)?;
    let record: EncryptedKeystoreStoreRecord = facet_json::from_str(
        str::from_utf8(&plain)
            .map_err(|_redacted| eyre::eyre!("encrypted keystore cache rejected"))?,
    )
    .map_err(|_redacted| eyre::eyre!("encrypted keystore cache rejected"))?;
    validate_record(&record)?;
    Ok(record.entries)
}

fn save_dpapi_file(path: &Path, entries: &[EncryptedKeystoreEntry]) -> eyre::Result<()> {
    let record = EncryptedKeystoreStoreRecord {
        schema_version: EncryptedKeystoreStoreRecord::SCHEMA_VERSION,
        entries: entries.to_vec(),
    };
    validate_record(&record)?;
    let parent = path
        .parent()
        .ok_or_else(|| eyre::eyre!("encrypted keystore cache directory unavailable"))?;
    fs::create_dir_all(parent)?;
    let plain = Zeroizing::new(facet_json::to_string(&record)?);
    let encrypted = dpapi::protect(plain.as_bytes(), false)?;
    eyre::ensure!(
        encrypted.len() <= MAX_STORE_FILE_BYTES,
        "encrypted keystore cache exceeds maximum size"
    );
    let temporary = parent.join(format!("signing-pfx-cache-{}.tmp", Uuid::new_v4()));
    let result = (|| -> eyre::Result<()> {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)?;
        file.write_all(&encrypted)?;
        file.sync_all()?;
        drop(file);
        replace_file(&temporary, path)?;
        Ok(())
    })();
    let _ = fs::remove_file(&temporary);
    result
}

fn validate_record(record: &EncryptedKeystoreStoreRecord) -> eyre::Result<()> {
    eyre::ensure!(
        record.schema_version == EncryptedKeystoreStoreRecord::SCHEMA_VERSION
            && record.entries.len() <= MAX_CACHED_KEYSTORES,
        "encrypted keystore cache rejected"
    );
    for entry in &record.entries {
        eyre::ensure!(
            entry.key_sha256.len() == 64
                && entry.key_sha256.bytes().all(|b| b.is_ascii_hexdigit())
                && !entry.pfx_base64.is_empty()
                && entry.pfx_base64.len() <= MAX_SIGNING_PFX_BASE64,
            "encrypted keystore cache entry rejected"
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::env;

    #[test]
    fn dpapi_encrypted_keystore_cache_persists_redacts_isolates_keys_and_rejects_tampering() {
        let dir = env::temp_dir().join(format!("teamy-pfx-cache-test-{}", Uuid::new_v4()));
        let path = dir.join(ENCRYPTED_KEYSTORE_CACHE_FILE_NAME);
        let cache = EncryptedKeystoreCache::at_path(path.clone()).unwrap();

        let pfx_a = b"U3ludGhldGljRW5jcnlwdGVkUEZYQQ==";
        let pfx_b = b"U3ludGhldGljRW5jcnlwdGVkUEZYQg==";
        assert!(
            cache
                .get("synthetic-acct", "op://Synthetic/Signing/pfx_base64")
                .unwrap()
                .is_none()
        );
        cache
            .put(
                "synthetic-acct",
                "op://Synthetic/Signing/pfx_base64",
                pfx_a,
                1_700_000_000_000,
            )
            .unwrap();
        assert!(!format!("{cache:?}").contains("U3ludGhldGlj"));

        // On-disk DPAPI file must not contain plaintext base64 or account/ref strings.
        let disk = fs::read(&path).unwrap();
        assert!(!disk.windows(pfx_a.len()).any(|w| w == pfx_a));
        assert!(!disk.windows(14).any(|w| w == b"synthetic-acct"));

        // Reload from disk preserves entry and isolates distinct account/ref pairs.
        let reloaded = EncryptedKeystoreCache::at_path(path.clone()).unwrap();
        assert_eq!(
            reloaded
                .get("synthetic-acct", "op://Synthetic/Signing/pfx_base64")
                .unwrap()
                .unwrap()
                .as_slice(),
            pfx_a
        );
        assert!(
            reloaded
                .get("other-acct", "op://Synthetic/Signing/pfx_base64")
                .unwrap()
                .is_none()
        );

        // Refreshing overwrites cleanly.
        reloaded
            .put(
                "synthetic-acct",
                "op://Synthetic/Signing/pfx_base64",
                pfx_b,
                1_700_000_001_000,
            )
            .unwrap();
        assert_eq!(
            EncryptedKeystoreCache::at_path(path.clone())
                .unwrap()
                .get("synthetic-acct", "op://Synthetic/Signing/pfx_base64")
                .unwrap()
                .unwrap()
                .as_slice(),
            pfx_b
        );

        // Rejects empty and oversized blobs.
        let _ = reloaded
            .put(
                "synthetic-acct",
                "op://Synthetic/Signing/pfx_base64",
                b"",
                1_700_000_002_000,
            )
            .unwrap_err();
        let oversized = vec![b'A'; MAX_SIGNING_PFX_BASE64 + 1];
        let _ = reloaded
            .put(
                "synthetic-acct",
                "op://Synthetic/Signing/pfx_base64",
                &oversized,
                1_700_000_002_000,
            )
            .unwrap_err();

        // Tampered file fails closed.
        fs::write(&path, b"tampered-ciphertext").unwrap();
        let _ = EncryptedKeystoreCache::at_path(path.clone()).unwrap_err();

        reloaded.clear().unwrap();
        assert!(!path.exists());
        let _ = fs::remove_dir(&dir);
    }
}
