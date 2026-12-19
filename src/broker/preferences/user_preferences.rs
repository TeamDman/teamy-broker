use super::approval_cooldown_seconds::ApprovalCooldownSeconds;
use super::approval_cooldowns::ApprovalCooldowns;
use super::user_preferences_preflight::UserPreferencesPreflight;
use super::user_preferences_v1::UserPreferencesV1;
use super::user_preferences_v1_read::UserPreferencesV1Read;
use crate::paths::AppHome;
use std::fs;
use std::fs::File;
use std::fs::OpenOptions;
use std::io::ErrorKind;
use std::io::Read;
use std::io::Write;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::str;
use uuid::Uuid;
use windows_sys::Win32::Storage::FileSystem::MOVEFILE_REPLACE_EXISTING;
use windows_sys::Win32::Storage::FileSystem::MOVEFILE_WRITE_THROUGH;
use windows_sys::Win32::Storage::FileSystem::MoveFileExW;

pub const USER_PREFERENCES_FILE_NAME: &str = "preferences.json";
pub const USER_PREFERENCES_SCHEMA_VERSION: u32 = UserPreferencesV1::SCHEMA_VERSION;
const MAX_USER_PREFERENCES_BYTES: usize = 4096;

/// Non-secret per-user preferences stored in `AppHome`.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct UserPreferences {
    pub approval_cooldowns: ApprovalCooldowns,
}

impl UserPreferences {
    /// Load saved user preferences from `home`, returning `Ok(None)` when no file exists.
    ///
    /// # Errors
    /// Returns I/O, size limit, UTF-8, unsupported schema, or validation errors.
    pub fn load_optional(home: &AppHome) -> eyre::Result<Option<Self>> {
        let path = home.file_path(USER_PREFERENCES_FILE_NAME);
        let file = match File::open(&path) {
            Ok(file) => file,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        let mut bytes = Vec::new();
        file.take(u64::try_from(MAX_USER_PREFERENCES_BYTES + 1)?)
            .read_to_end(&mut bytes)?;
        eyre::ensure!(
            bytes.len() <= MAX_USER_PREFERENCES_BYTES,
            "preferences file exceeds the {MAX_USER_PREFERENCES_BYTES}-byte size limit"
        );
        let text = str::from_utf8(&bytes)?;
        Self::parse_json(text).map(Some)
    }

    /// Load effective preferences for an approval dialog from the resolved `AppHome`.
    ///
    /// Falls back to safe built-in defaults with a structured warning if the file cannot be loaded.
    #[must_use]
    pub fn load_for_dialog() -> Self {
        match AppHome::resolve() {
            Ok(home) => Self::load_for_dialog_in(&home),
            Err(_redacted) => {
                tracing::warn!(
                    default_approve_cooldown_seconds =
                        ApprovalCooldownSeconds::DEFAULT_APPROVE_SECONDS,
                    default_deny_cooldown_seconds = ApprovalCooldownSeconds::DEFAULT_DENY_SECONDS,
                    "Application home unavailable; using default approval cooldowns"
                );
                Self::default()
            }
        }
    }

    /// Load effective preferences for an approval dialog from an explicit `AppHome`.
    ///
    /// Falls back to safe built-in defaults with a structured warning if the file is invalid.
    #[must_use]
    pub fn load_for_dialog_in(home: &AppHome) -> Self {
        match Self::load_optional(home) {
            Ok(Some(preferences)) => preferences,
            Ok(None) => Self::default(),
            Err(_redacted) => {
                tracing::warn!(
                    default_approve_cooldown_seconds =
                        ApprovalCooldownSeconds::DEFAULT_APPROVE_SECONDS,
                    default_deny_cooldown_seconds = ApprovalCooldownSeconds::DEFAULT_DENY_SECONDS,
                    "User preferences file is invalid; using default approval cooldowns"
                );
                Self::default()
            }
        }
    }

    /// Decode and validate a versioned preferences JSON document.
    ///
    /// # Errors
    /// Returns JSON, unsupported-version, or cooldown-range errors.
    pub fn parse_json(input: &str) -> eyre::Result<Self> {
        let preflight: UserPreferencesPreflight = facet_json::from_str(input)?;
        let version = preflight.schema_version()?;
        eyre::ensure!(
            version == UserPreferencesV1::SCHEMA_VERSION,
            "unsupported preferences schema_version {version}; supported version is {}",
            UserPreferencesV1::SCHEMA_VERSION
        );
        let document: UserPreferencesV1Read = facet_json::from_str(input)?;
        document.into_preferences()
    }

    /// Serialize using the latest supported document schema.
    ///
    /// # Errors
    /// Returns serialization or encoded size limit errors.
    pub fn to_json(&self) -> eyre::Result<String> {
        let encoded = facet_json::to_string_pretty(&UserPreferencesV1::from(self))?;
        eyre::ensure!(
            encoded.len() <= MAX_USER_PREFERENCES_BYTES,
            "preferences file exceeds the {MAX_USER_PREFERENCES_BYTES}-byte size limit"
        );
        Ok(encoded)
    }

    /// Atomically publish preferences into `home`, returning whether on-disk bytes changed.
    ///
    /// # Errors
    /// Returns directory creation, serialization, I/O, or atomic replacement errors.
    pub fn save(&self, home: &AppHome) -> eyre::Result<bool> {
        let encoded = self.to_json()?;
        let destination = home.file_path(USER_PREFERENCES_FILE_NAME);
        if fs::read(&destination).is_ok_and(|bytes| bytes == encoded.as_bytes()) {
            return Ok(false);
        }
        home.ensure_dir()?;
        let temporary = home.file_path(&format!("preferences-{}.tmp", Uuid::new_v4()));
        let result = (|| -> eyre::Result<()> {
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&temporary)?;
            file.write_all(encoded.as_bytes())?;
            file.sync_all()?;
            drop(file);
            replace_file(&temporary, &destination)
        })();
        let _ = fs::remove_file(&temporary);
        result?;
        Ok(true)
    }

    /// Remove the saved preferences file from `home`, returning whether a file was removed.
    ///
    /// # Errors
    /// Returns filesystem errors other than `NotFound`.
    pub fn remove(home: &AppHome) -> eyre::Result<bool> {
        let path = home.file_path(USER_PREFERENCES_FILE_NAME);
        match fs::remove_file(&path) {
            Ok(()) => Ok(true),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
            Err(error) => Err(error.into()),
        }
    }
}

fn replace_file(source: &Path, destination: &Path) -> eyre::Result<()> {
    let source_wide: Vec<u16> = source.as_os_str().encode_wide().chain(Some(0)).collect();
    let destination_wide: Vec<u16> = destination
        .as_os_str()
        .encode_wide()
        .chain(Some(0))
        .collect();
    // SAFETY: both NUL-terminated UTF-16 paths remain live for the synchronous Win32 rename call.
    let replaced = unsafe {
        MoveFileExW(
            source_wide.as_ptr(),
            destination_wide.as_ptr(),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    };
    eyre::ensure!(replaced != 0, "atomic preferences replacement failed");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::env;

    #[test]
    fn defaults_are_three_seconds_approve_and_one_second_deny() {
        let prefs = UserPreferences::default();
        assert_eq!(prefs.approval_cooldowns.approve_seconds(), 3);
        assert_eq!(prefs.approval_cooldowns.deny_seconds(), 1);
    }

    #[test]
    fn json_roundtrips_and_rejects_malformed_or_unsupported_documents() {
        let prefs = UserPreferences {
            approval_cooldowns: ApprovalCooldowns {
                approve: ApprovalCooldownSeconds::try_from(4).unwrap(),
                deny: ApprovalCooldownSeconds::try_from(2).unwrap(),
            },
        };
        let encoded = prefs.to_json().unwrap();
        assert!(encoded.contains(r#""schema_version": 1"#));
        assert_eq!(UserPreferences::parse_json(&encoded).unwrap(), prefs);

        for invalid in [
            "{}",
            r#"{"schema_version":2,"approve_cooldown_seconds":3,"deny_cooldown_seconds":1}"#,
            r#"{"schema_version":null,"approve_cooldown_seconds":3,"deny_cooldown_seconds":1}"#,
            r#"{"schema_version":1,"approve_cooldown_seconds":null,"deny_cooldown_seconds":1}"#,
            r#"{"schema_version":1,"approve_cooldown_seconds":3,"deny_cooldown_seconds":null}"#,
            r#"{"schema_version":1,"approve_cooldown_seconds":"3","deny_cooldown_seconds":1}"#,
            r#"{"schema_version":1,"approve_cooldown_seconds":1.5,"deny_cooldown_seconds":1}"#,
            r#"{"schema_version":1,"approve_cooldown_seconds":-1,"deny_cooldown_seconds":1}"#,
            r#"{"schema_version":1,"approve_cooldown_seconds":60,"deny_cooldown_seconds":1}"#,
            r#"{"schema_version":1,"approve_cooldown_seconds":3,"deny_cooldown_seconds":60}"#,
            r#"{"schema_version":1,"approve_cooldown_seconds":3}"#,
            "not-json",
        ] {
            let _ = UserPreferences::parse_json(invalid).unwrap_err();
        }
    }

    #[test]
    fn dialog_loader_returns_saved_values_and_falls_back_cleanly_on_missing_or_invalid() {
        let home = AppHome(env::temp_dir().join(format!("teamy-prefs-dialog-{}", Uuid::new_v4())));
        assert_eq!(
            UserPreferences::load_for_dialog_in(&home),
            UserPreferences::default()
        );
        let custom = UserPreferences {
            approval_cooldowns: ApprovalCooldowns {
                approve: ApprovalCooldownSeconds::try_from(5).unwrap(),
                deny: ApprovalCooldownSeconds::try_from(2).unwrap(),
            },
        };
        assert!(custom.save(&home).unwrap());
        assert_eq!(UserPreferences::load_for_dialog_in(&home), custom);

        fs::write(home.file_path(USER_PREFERENCES_FILE_NAME), b"{broken").unwrap();
        assert_eq!(
            UserPreferences::load_for_dialog_in(&home),
            UserPreferences::default()
        );
        let _ = UserPreferences::load_optional(&home).unwrap_err();

        assert!(UserPreferences::remove(&home).unwrap());
        assert!(!UserPreferences::remove(&home).unwrap());
        fs::remove_dir(&home.0).unwrap();
    }
}
