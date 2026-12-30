use super::approval_cooldown_seconds::ApprovalCooldownSeconds;
use super::approval_cooldowns::ApprovalCooldowns;
use super::max_app_signing_grant_duration_seconds::MaxAppSigningGrantDurationSeconds;
use super::max_grant_duration_seconds::MaxGrantDurationSeconds;
use super::max_service_update_grant_duration_seconds::MaxServiceUpdateGrantDurationSeconds;
use super::user_preferences_preflight::UserPreferencesPreflight;
use super::user_preferences_v1::UserPreferencesV1;
use super::user_preferences_v1_read::UserPreferencesV1Read;
use crate::paths::AppHome;
use crate::platform::atomic_file::replace_file;
use crate::protocol::SensitivityTier;
use std::fs;
use std::fs::File;
use std::fs::OpenOptions;
use std::io;
use std::io::ErrorKind;
use std::io::Read;
use std::io::Write;
use std::str;
use uuid::Uuid;

pub const USER_PREFERENCES_FILE_NAME: &str = "preferences.json";
pub const USER_PREFERENCES_SCHEMA_VERSION: u32 = UserPreferencesV1::SCHEMA_VERSION;
const MAX_USER_PREFERENCES_BYTES: usize = 4096;

/// Non-secret per-user preferences stored in `AppHome`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UserPreferences {
    pub approval_cooldowns: ApprovalCooldowns,
    pub max_grant_duration: MaxGrantDurationSeconds,
    pub max_app_signing_grant_duration: MaxAppSigningGrantDurationSeconds,
    pub max_service_update_grant_duration: MaxServiceUpdateGrantDurationSeconds,
    pub suppress_desktop_dialog_in_fullscreen: bool,
    pub auto_route_to_connected_phone: bool,
}

impl Default for UserPreferences {
    fn default() -> Self {
        Self {
            approval_cooldowns: ApprovalCooldowns::default(),
            max_grant_duration: MaxGrantDurationSeconds::default(),
            max_app_signing_grant_duration: MaxAppSigningGrantDurationSeconds::default(),
            max_service_update_grant_duration: MaxServiceUpdateGrantDurationSeconds::default(),
            suppress_desktop_dialog_in_fullscreen:
                Self::DEFAULT_SUPPRESS_DESKTOP_DIALOG_IN_FULLSCREEN,
            auto_route_to_connected_phone: Self::DEFAULT_AUTO_ROUTE_TO_CONNECTED_PHONE,
        }
    }
}

impl UserPreferences {
    pub const DEFAULT_SUPPRESS_DESKTOP_DIALOG_IN_FULLSCREEN: bool = true;
    pub const DEFAULT_AUTO_ROUTE_TO_CONNECTED_PHONE: bool = true;
    /// Configured maximum remembered grant duration in seconds for `tier`.
    #[must_use]
    pub const fn max_grant_duration_for_tier(self, tier: SensitivityTier) -> u64 {
        match tier {
            SensitivityTier::StandardSecret => self.max_grant_duration.as_u64(),
            SensitivityTier::AppCodeSigning => self.max_app_signing_grant_duration.as_u64(),
            SensitivityTier::PrivilegedServiceUpdate => {
                self.max_service_update_grant_duration.as_u64()
            }
            SensitivityTier::LocalTlsCertificate => 0,
        }
    }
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
            Err(error) => {
                tracing::warn!(
                    %error,
                    kind = ?error.downcast_ref::<io::Error>().map(io::Error::kind),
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
            Err(error) => {
                tracing::warn!(
                    %error,
                    kind = ?error.downcast_ref::<io::Error>().map(io::Error::kind),
                    default_approve_cooldown_seconds =
                        ApprovalCooldownSeconds::DEFAULT_APPROVE_SECONDS,
                    default_deny_cooldown_seconds = ApprovalCooldownSeconds::DEFAULT_DENY_SECONDS,
                    "Could not load user preferences; using default approval cooldowns"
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
        match fs::read(&destination) {
            Ok(bytes) if bytes == encoded.as_bytes() => return Ok(false),
            Err(error) if error.kind() != ErrorKind::NotFound => return Err(error.into()),
            Ok(_) | Err(_) => {}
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
            replace_file(&temporary, &destination).map_err(Into::into)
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::env;

    #[test]
    fn defaults_are_three_seconds_approve_one_second_deny_and_seven_day_max_grant() {
        let prefs = UserPreferences::default();
        assert_eq!(prefs.approval_cooldowns.approve_seconds(), 3);
        assert_eq!(prefs.approval_cooldowns.deny_seconds(), 1);
        assert_eq!(
            prefs.max_grant_duration.as_u64(),
            MaxGrantDurationSeconds::DEFAULT_SECONDS
        );
        assert_eq!(
            prefs.max_app_signing_grant_duration.as_u64(),
            MaxAppSigningGrantDurationSeconds::DEFAULT_SECONDS
        );
        assert_eq!(
            prefs.max_service_update_grant_duration.as_u64(),
            MaxServiceUpdateGrantDurationSeconds::DEFAULT_SECONDS
        );
        assert_eq!(
            prefs.max_grant_duration_for_tier(SensitivityTier::StandardSecret),
            604_800
        );
        assert_eq!(
            prefs.max_grant_duration_for_tier(SensitivityTier::AppCodeSigning),
            14_400
        );
        assert_eq!(
            prefs.max_grant_duration_for_tier(SensitivityTier::PrivilegedServiceUpdate),
            1_800
        );
        assert_eq!(
            prefs.max_grant_duration_for_tier(SensitivityTier::LocalTlsCertificate),
            0
        );
        assert!(prefs.suppress_desktop_dialog_in_fullscreen);
        assert!(prefs.auto_route_to_connected_phone);
    }

    #[test]
    fn json_roundtrips_backwards_compatible_v1_and_rejects_malformed_documents() {
        let prefs = UserPreferences {
            approval_cooldowns: ApprovalCooldowns {
                approve: ApprovalCooldownSeconds::try_from(4).unwrap(),
                deny: ApprovalCooldownSeconds::try_from(2).unwrap(),
            },
            max_grant_duration: MaxGrantDurationSeconds::try_from(14_400).unwrap(),
            max_app_signing_grant_duration: MaxAppSigningGrantDurationSeconds::try_from(3_600)
                .unwrap(),
            max_service_update_grant_duration: MaxServiceUpdateGrantDurationSeconds::try_from(600)
                .unwrap(),
            suppress_desktop_dialog_in_fullscreen: false,
            auto_route_to_connected_phone: false,
        };
        let encoded = prefs.to_json().unwrap();
        assert!(encoded.contains(r#""schema_version": 1"#));
        assert!(encoded.contains(r#""max_grant_duration_seconds": 14400"#));
        assert!(encoded.contains(r#""max_app_signing_grant_duration_seconds": 3600"#));
        assert!(encoded.contains(r#""max_service_update_grant_duration_seconds": 600"#));
        assert!(encoded.contains(r#""suppress_desktop_dialog_in_fullscreen": false"#));
        assert!(encoded.contains(r#""auto_route_to_connected_phone": false"#));
        assert_eq!(UserPreferences::parse_json(&encoded).unwrap(), prefs);

        // Existing v1 files written before per-tier, fullscreen, and auto-route fields remain valid with defaults.
        let legacy_v1 =
            r#"{"schema_version":1,"approve_cooldown_seconds":5,"deny_cooldown_seconds":2}"#;
        let parsed_legacy = UserPreferences::parse_json(legacy_v1).unwrap();
        assert_eq!(parsed_legacy.approval_cooldowns.approve_seconds(), 5);
        assert_eq!(parsed_legacy.approval_cooldowns.deny_seconds(), 2);
        assert_eq!(
            parsed_legacy.max_grant_duration,
            MaxGrantDurationSeconds::default()
        );
        assert_eq!(
            parsed_legacy.max_app_signing_grant_duration,
            MaxAppSigningGrantDurationSeconds::default()
        );
        assert_eq!(
            parsed_legacy.max_service_update_grant_duration,
            MaxServiceUpdateGrantDurationSeconds::default()
        );
        assert!(parsed_legacy.suppress_desktop_dialog_in_fullscreen);
        assert!(parsed_legacy.auto_route_to_connected_phone);

        let v1_with_standard_only = r#"{"schema_version":1,"approve_cooldown_seconds":3,"deny_cooldown_seconds":1,"max_grant_duration_seconds":86400}"#;
        let parsed_standard_only = UserPreferences::parse_json(v1_with_standard_only).unwrap();
        assert_eq!(parsed_standard_only.max_grant_duration.as_u64(), 86_400);
        assert_eq!(
            parsed_standard_only.max_app_signing_grant_duration.as_u64(),
            14_400
        );
        assert_eq!(
            parsed_standard_only
                .max_service_update_grant_duration
                .as_u64(),
            1_800
        );
        assert!(parsed_standard_only.suppress_desktop_dialog_in_fullscreen);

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
            r#"{"schema_version":1,"approve_cooldown_seconds":3,"deny_cooldown_seconds":1,"max_grant_duration_seconds":null}"#,
            r#"{"schema_version":1,"approve_cooldown_seconds":3,"deny_cooldown_seconds":1,"max_grant_duration_seconds":"3600"}"#,
            r#"{"schema_version":1,"approve_cooldown_seconds":3,"deny_cooldown_seconds":1,"max_grant_duration_seconds":-1}"#,
            r#"{"schema_version":1,"approve_cooldown_seconds":3,"deny_cooldown_seconds":1,"max_grant_duration_seconds":604801}"#,
            r#"{"schema_version":1,"approve_cooldown_seconds":3,"deny_cooldown_seconds":1,"max_app_signing_grant_duration_seconds":14401}"#,
            r#"{"schema_version":1,"approve_cooldown_seconds":3,"deny_cooldown_seconds":1,"max_app_signing_grant_duration_seconds":null}"#,
            r#"{"schema_version":1,"approve_cooldown_seconds":3,"deny_cooldown_seconds":1,"max_service_update_grant_duration_seconds":1801}"#,
            r#"{"schema_version":1,"approve_cooldown_seconds":3,"deny_cooldown_seconds":1,"max_service_update_grant_duration_seconds":"600"}"#,
            r#"{"schema_version":1,"approve_cooldown_seconds":3,"deny_cooldown_seconds":1,"suppress_desktop_dialog_in_fullscreen":null}"#,
            r#"{"schema_version":1,"approve_cooldown_seconds":3,"deny_cooldown_seconds":1,"suppress_desktop_dialog_in_fullscreen":"true"}"#,
            r#"{"schema_version":1,"approve_cooldown_seconds":3,"deny_cooldown_seconds":1,"suppress_desktop_dialog_in_fullscreen":1}"#,
            r#"{"schema_version":1,"approve_cooldown_seconds":3,"deny_cooldown_seconds":1,"auto_route_to_connected_phone":null}"#,
            r#"{"schema_version":1,"approve_cooldown_seconds":3,"deny_cooldown_seconds":1,"auto_route_to_connected_phone":"true"}"#,
            r#"{"schema_version":1,"approve_cooldown_seconds":3,"deny_cooldown_seconds":1,"auto_route_to_connected_phone":1}"#,
            r#"{"schema_version":1,"approve_cooldown_seconds":3}"#,
            r#"{"schema_version":1,"approve_cooldown_seconds":3,"deny_cooldown_seconds":1,"approve_cooldown_secs":0}"#,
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
            max_grant_duration: MaxGrantDurationSeconds::try_from(3_600).unwrap(),
            max_app_signing_grant_duration: MaxAppSigningGrantDurationSeconds::try_from(1_800)
                .unwrap(),
            max_service_update_grant_duration: MaxServiceUpdateGrantDurationSeconds::try_from(600)
                .unwrap(),
            suppress_desktop_dialog_in_fullscreen: false,
            auto_route_to_connected_phone: false,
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
