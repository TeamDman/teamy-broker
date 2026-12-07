use super::identity;
use crate::paths::AppHome;
use eyre::WrapErr;
use facet::Facet;
use facet_json::RawJson;
use std::error::Error;
use std::fmt;
use std::fs::File;
use std::io::ErrorKind;
use std::io::Read;
use std::str;

pub const USER_SETUP_FILE_NAME: &str = "user-setup.json";
pub const USER_SETUP_SCHEMA_VERSION: u32 = 1;
const MAX_USER_SETUP_BYTES: usize = 4096;

/// First-time user setup and interactive-session failures with safe, actionable static messages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SetupError {
    NotCompleted,
    UserMismatch,
    InvalidSetupRecord,
    NonInteractiveDesktop,
    OpExecutableMissing,
    OpUnavailable,
    OpAccountsUnavailable,
    SaveFailed,
}

impl SetupError {
    #[must_use]
    pub const fn message(self) -> &'static str {
        match self {
            Self::NotCompleted => {
                "First-time setup has not been completed for this Windows user; run `teamy-broker setup` from an interactive desktop terminal"
            }
            Self::UserMismatch => {
                "Broker setup record belongs to a different Windows user; run `teamy-broker setup` as this user from an interactive desktop terminal"
            }
            Self::InvalidSetupRecord => {
                "Broker setup record is invalid or uses an unsupported schema; re-run `teamy-broker setup` from an interactive desktop terminal"
            }
            Self::NonInteractiveDesktop => {
                "Interactive Windows desktop (WinSta0\\Default) is required; isolated or non-interactive sessions cannot display approval dialogs — start `teamy-broker serve` from your interactive desktop"
            }
            Self::OpExecutableMissing => "1Password CLI executable path cannot be empty",
            Self::OpUnavailable => {
                "1Password CLI (`op`) check failed; verify `op.exe` is installed and accessible before running `teamy-broker setup`"
            }
            Self::OpAccountsUnavailable => {
                "No 1Password CLI desktop accounts detected (`op account list`); enable 1Password CLI desktop integration and re-run `teamy-broker setup`"
            }
            Self::SaveFailed => "Broker first-time setup record could not be saved",
        }
    }
}

impl fmt::Display for SetupError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.message())
    }
}

impl Error for SetupError {}

/// Per-user first-time setup record stored in `AppHome`. Contains no secrets or item metadata.
#[derive(Facet, Clone, PartialEq, Eq)]
pub struct UserSetupRecord {
    pub schema_version: u32,
    pub user_sid: String,
    pub op_executable: String,
    pub completed_unix_ms: u64,
}

impl fmt::Debug for UserSetupRecord {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("UserSetupRecord([redacted])")
    }
}

#[derive(Debug, Facet)]
struct UserSetupPreflight {
    #[facet(default = RawJson::new("null"))]
    schema_version: RawJson<'static>,
}

impl UserSetupPreflight {
    fn schema_version(&self) -> eyre::Result<u32> {
        self.schema_version
            .as_str()
            .trim()
            .parse()
            .wrap_err("setup schema_version must be an unsigned integer")
    }
}

impl UserSetupRecord {
    /// Validate invariants before saving or trusting a setup record.
    ///
    /// # Errors
    /// Returns [`SetupError::InvalidSetupRecord`] on unsupported schema or empty fields.
    pub fn validate(&self) -> eyre::Result<()> {
        eyre::ensure!(
            self.schema_version == USER_SETUP_SCHEMA_VERSION
                && !self.user_sid.trim().is_empty()
                && !self.op_executable.trim().is_empty()
                && !self.op_executable.contains('\0'),
            SetupError::InvalidSetupRecord
        );
        Ok(())
    }

    /// Serialize this validated setup record to bounded JSON.
    ///
    /// # Errors
    /// Returns [`SetupError::InvalidSetupRecord`] if validation or size checks fail.
    pub fn to_json(&self) -> eyre::Result<String> {
        self.validate()?;
        let encoded =
            facet_json::to_string_pretty(self).map_err(|_redacted| SetupError::SaveFailed)?;
        eyre::ensure!(
            encoded.len() <= MAX_USER_SETUP_BYTES,
            SetupError::InvalidSetupRecord
        );
        Ok(encoded)
    }

    /// Decode and validate a setup record JSON string.
    ///
    /// # Errors
    /// Returns [`SetupError::InvalidSetupRecord`] on malformed or unsupported documents.
    pub fn parse_json(input: &str) -> eyre::Result<Self> {
        let preflight: UserSetupPreflight =
            facet_json::from_str(input).map_err(|_redacted| SetupError::InvalidSetupRecord)?;
        let version = preflight
            .schema_version()
            .map_err(|_redacted| SetupError::InvalidSetupRecord)?;
        eyre::ensure!(
            version == USER_SETUP_SCHEMA_VERSION,
            SetupError::InvalidSetupRecord
        );
        let record: Self =
            facet_json::from_str(input).map_err(|_redacted| SetupError::InvalidSetupRecord)?;
        record.validate()?;
        Ok(record)
    }
}

/// Load and verify the setup record for the expected Windows user SID in `home`.
///
/// # Errors
/// Returns [`SetupError::NotCompleted`], [`SetupError::UserMismatch`], or [`SetupError::InvalidSetupRecord`].
pub fn load_for_sid(home: &AppHome, expected_sid: &str) -> eyre::Result<UserSetupRecord> {
    let path = home.file_path(USER_SETUP_FILE_NAME);
    let file = match File::open(&path) {
        Ok(file) => file,
        Err(error) if error.kind() == ErrorKind::NotFound => {
            return Err(SetupError::NotCompleted.into());
        }
        Err(_redacted) => return Err(SetupError::InvalidSetupRecord.into()),
    };
    let mut bytes = Vec::new();
    file.take(u64::try_from(MAX_USER_SETUP_BYTES + 1)?)
        .read_to_end(&mut bytes)
        .map_err(|_redacted| SetupError::InvalidSetupRecord)?;
    eyre::ensure!(
        bytes.len() <= MAX_USER_SETUP_BYTES,
        SetupError::InvalidSetupRecord
    );
    let text = str::from_utf8(&bytes).map_err(|_redacted| SetupError::InvalidSetupRecord)?;
    let record = UserSetupRecord::parse_json(text)?;
    eyre::ensure!(record.user_sid == expected_sid, SetupError::UserMismatch);
    Ok(record)
}

/// Load and verify first-time setup for the current Windows user from `AppHome`.
///
/// # Errors
/// Returns [`SetupError`] when setup is missing, invalid, or belongs to another user.
pub fn require_for_current_user() -> eyre::Result<UserSetupRecord> {
    let home = AppHome::resolve()?;
    let current_sid = identity::sid()?;
    load_for_sid(&home, &current_sid)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::env;
    use std::fs;
    use uuid::Uuid;

    fn sample_record() -> UserSetupRecord {
        UserSetupRecord {
            schema_version: USER_SETUP_SCHEMA_VERSION,
            user_sid: "S-1-5-21-0-0-0-1000".into(),
            op_executable: "op.exe".into(),
            completed_unix_ms: 1_700_000_000_000,
        }
    }

    #[test]
    fn missing_file_reports_not_completed() {
        let home = AppHome(env::temp_dir().join(format!("teamy-setup-missing-{}", Uuid::new_v4())));
        let error = load_for_sid(&home, "S-1-5-21-0-0-0-1000").unwrap_err();
        assert_eq!(
            error.downcast_ref::<SetupError>(),
            Some(&SetupError::NotCompleted)
        );
    }

    #[test]
    fn valid_record_roundtrips_and_redacts_debug() {
        let home = AppHome(env::temp_dir().join(format!("teamy-setup-valid-{}", Uuid::new_v4())));
        home.ensure_dir().unwrap();
        let record = sample_record();
        assert_eq!(format!("{record:?}"), "UserSetupRecord([redacted])");
        let path = home.file_path(USER_SETUP_FILE_NAME);
        fs::write(&path, record.to_json().unwrap()).unwrap();
        let loaded = load_for_sid(&home, "S-1-5-21-0-0-0-1000").unwrap();
        assert_eq!(loaded, record);
        fs::remove_file(&path).unwrap();
        fs::remove_dir(&home.0).unwrap();
    }

    #[test]
    fn different_sid_reports_user_mismatch() {
        let home = AppHome(env::temp_dir().join(format!("teamy-setup-sid-{}", Uuid::new_v4())));
        home.ensure_dir().unwrap();
        let path = home.file_path(USER_SETUP_FILE_NAME);
        fs::write(&path, sample_record().to_json().unwrap()).unwrap();
        let error = load_for_sid(&home, "S-1-5-21-0-0-0-2000").unwrap_err();
        assert_eq!(
            error.downcast_ref::<SetupError>(),
            Some(&SetupError::UserMismatch)
        );
        fs::remove_file(&path).unwrap();
        fs::remove_dir(&home.0).unwrap();
    }

    #[test]
    fn malformed_unsupported_and_oversized_records_fail_closed() {
        let home = AppHome(env::temp_dir().join(format!("teamy-setup-bad-{}", Uuid::new_v4())));
        home.ensure_dir().unwrap();
        let path = home.file_path(USER_SETUP_FILE_NAME);
        for payload in [
            b"{}".as_slice(),
            br#"{"schema_version":2,"user_sid":"S-1","op_executable":"op.exe","completed_unix_ms":1}"#,
            br#"{"schema_version":1,"user_sid":"S-1","op_executable":"","completed_unix_ms":1}"#,
            b"not-json",
            &[0xff],
        ] {
            fs::write(&path, payload).unwrap();
            let error = load_for_sid(&home, "S-1").unwrap_err();
            assert_eq!(
                error.downcast_ref::<SetupError>(),
                Some(&SetupError::InvalidSetupRecord)
            );
        }
        fs::write(&path, vec![b' '; MAX_USER_SETUP_BYTES + 1]).unwrap();
        let error = load_for_sid(&home, "S-1").unwrap_err();
        assert_eq!(
            error.downcast_ref::<SetupError>(),
            Some(&SetupError::InvalidSetupRecord)
        );
        fs::remove_file(&path).unwrap();
        fs::remove_dir(&home.0).unwrap();
    }
}
