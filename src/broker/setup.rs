use crate::paths::AppHome;
use crate::platform::identity;
use crate::platform::interactive_desktop;
use crate::platform::user_setup::SetupError;
use crate::platform::user_setup::USER_SETUP_FILE_NAME;
use crate::platform::user_setup::USER_SETUP_SCHEMA_VERSION;
use crate::platform::user_setup::UserSetupRecord;
use crate::protocol::wire;
use facet::Facet;
use std::env;
use std::fs;
use std::fs::OpenOptions;
use std::io::Write;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::path::PathBuf;
use std::process::Stdio;
use std::str;
use std::time::Duration;
use tokio::io::AsyncReadExt;
use tokio::process::Command;
use tokio::time;
use uuid::Uuid;
use windows_sys::Win32::Storage::FileSystem::MOVEFILE_REPLACE_EXISTING;
use windows_sys::Win32::Storage::FileSystem::MOVEFILE_WRITE_THROUGH;
use windows_sys::Win32::Storage::FileSystem::MoveFileExW;

const MAX_OP_CHECK_BYTES: usize = 65_536;

/// Non-secret first-time setup readiness report.
#[derive(Debug, Facet, PartialEq, Eq)]
pub struct SetupReport {
    pub schema_version: u32,
    pub interactive_desktop_verified: bool,
    pub op_available: bool,
    pub op_account_count: u64,
    pub saved: bool,
}

#[derive(Debug, Facet)]
struct OpAccountEntry {
    account_uuid: String,
}

/// Perform interactive first-time setup for the current Windows user.
///
/// Validates that the process runs on `WinSta0\Default`, verifies `op` CLI and desktop account
/// availability without touching any vault item, and saves the SID-bound setup record in `AppHome`.
///
/// # Errors
/// Returns [`SetupError`] when desktop, `op` CLI, account integration, or persistence checks fail.
pub async fn run(op_executable: PathBuf) -> eyre::Result<SetupReport> {
    let op_string = op_executable
        .to_str()
        .ok_or(SetupError::OpExecutableMissing)?;
    eyre::ensure!(
        !op_string.trim().is_empty() && !op_string.contains('\0'),
        SetupError::OpExecutableMissing
    );
    interactive_desktop::ensure_interactive_desktop()?;
    let op_account_count = verify_one_password_cli(&op_executable).await?;
    let home = AppHome::resolve()?;
    let user_sid = identity::sid()?;
    let record = UserSetupRecord {
        schema_version: USER_SETUP_SCHEMA_VERSION,
        user_sid,
        op_executable: op_string.to_owned(),
        completed_unix_ms: wire::unix_ms()?,
    };
    save_record(&home, &record)?;
    tracing::info!(
        schema_version = USER_SETUP_SCHEMA_VERSION,
        op_account_count,
        "First-time broker setup completed for current user"
    );
    Ok(SetupReport {
        schema_version: USER_SETUP_SCHEMA_VERSION,
        interactive_desktop_verified: true,
        op_available: true,
        op_account_count,
        saved: true,
    })
}

async fn verify_one_password_cli(executable: &Path) -> eyre::Result<u64> {
    let _version = run_op_command(executable, &["--version"], Duration::from_secs(10))
        .await
        .map_err(|_redacted| SetupError::OpUnavailable)?;
    let accounts_json = run_op_command(
        executable,
        &["account", "list", "--format", "json"],
        Duration::from_secs(15),
    )
    .await
    .map_err(|_redacted| SetupError::OpAccountsUnavailable)?;
    count_op_accounts(&accounts_json)
}

async fn run_op_command(
    executable: &Path,
    args: &[&str],
    deadline: Duration,
) -> eyre::Result<String> {
    let mut command = Command::new(executable);
    command
        .args(args)
        .env_remove("OP_SERVICE_ACCOUNT_TOKEN")
        .env_remove("OP_CONNECT_TOKEN")
        .env_remove("OP_CONNECT_HOST")
        .env_remove("OP_SESSION")
        .env("OP_BIOMETRIC_UNLOCK_ENABLED", "true")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    for (key, _value) in env::vars_os() {
        if key.to_string_lossy().starts_with("OP_SESSION_") {
            command.env_remove(key);
        }
    }
    #[cfg(windows)]
    command.creation_flags(0x0800_0000);
    let mut child = command
        .spawn()
        .map_err(|_redacted| eyre::eyre!("op spawn failed"))?;
    let mut stdout = child
        .stdout
        .take()
        .ok_or_else(|| eyre::eyre!("op stdout unavailable"))?;
    let mut bytes = Vec::new();
    let operation = async {
        (&mut stdout)
            .take(u64::try_from(MAX_OP_CHECK_BYTES + 1)?)
            .read_to_end(&mut bytes)
            .await?;
        eyre::ensure!(bytes.len() <= MAX_OP_CHECK_BYTES, "op output too large");
        eyre::ensure!(child.wait().await?.success(), "op check failed");
        Ok::<_, eyre::Report>(())
    };
    time::timeout(deadline, operation)
        .await
        .map_err(|_redacted| eyre::eyre!("op check timed out"))??;
    let text = str::from_utf8(&bytes).map_err(|_redacted| eyre::eyre!("op output not utf8"))?;
    Ok(text.to_owned())
}

pub(crate) fn count_op_accounts(json: &str) -> eyre::Result<u64> {
    let entries: Vec<OpAccountEntry> =
        facet_json::from_str(json).map_err(|_redacted| SetupError::OpAccountsUnavailable)?;
    let valid_count = entries
        .iter()
        .filter(|entry| !entry.account_uuid.trim().is_empty())
        .count();
    eyre::ensure!(valid_count > 0, SetupError::OpAccountsUnavailable);
    u64::try_from(valid_count).map_err(|_redacted| SetupError::OpAccountsUnavailable.into())
}

pub(crate) fn save_record(home: &AppHome, record: &UserSetupRecord) -> eyre::Result<()> {
    let encoded = record.to_json()?;
    home.ensure_dir()
        .map_err(|_redacted| SetupError::SaveFailed)?;
    let temporary = home.file_path(&format!("user-setup-{}.tmp", Uuid::new_v4()));
    let destination = home.file_path(USER_SETUP_FILE_NAME);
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
    result.map_err(|_redacted| SetupError::SaveFailed.into())
}

fn replace_file(source: &Path, destination: &Path) -> eyre::Result<()> {
    let source_wide: Vec<u16> = source.as_os_str().encode_wide().chain(Some(0)).collect();
    let destination_wide: Vec<u16> = destination
        .as_os_str()
        .encode_wide()
        .chain(Some(0))
        .collect();
    // SAFETY: both NUL-terminated UTF-16 paths remain valid for the synchronous Win32 rename call.
    let replaced = unsafe {
        MoveFileExW(
            source_wide.as_ptr(),
            destination_wide.as_ptr(),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    };
    eyre::ensure!(replaced != 0, SetupError::SaveFailed);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::user_setup::load_for_sid;

    #[test]
    fn count_op_accounts_accepts_nonempty_and_rejects_empty_or_malformed() {
        let one = r#"[{"url":"https://my.1password.com","email":"synthetic@example.invalid","user_uuid":"U1","account_uuid":"A1"}]"#;
        assert_eq!(count_op_accounts(one).unwrap(), 1);
        let two = r#"[{"account_uuid":"A1"},{"account_uuid":"A2"}]"#;
        assert_eq!(count_op_accounts(two).unwrap(), 2);
        for bad in ["[]", r#"[{"account_uuid":""}]"#, "{}", "not-json"] {
            let error = count_op_accounts(bad).unwrap_err();
            assert_eq!(
                error.downcast_ref::<SetupError>(),
                Some(&SetupError::OpAccountsUnavailable)
            );
        }
    }

    #[test]
    fn save_record_writes_and_replaces_atomically() {
        let home = AppHome(env::temp_dir().join(format!("teamy-setup-save-{}", Uuid::new_v4())));
        let first = UserSetupRecord {
            schema_version: USER_SETUP_SCHEMA_VERSION,
            user_sid: "S-1-5-21-0-0-0-1001".into(),
            op_executable: "op.exe".into(),
            completed_unix_ms: 100,
        };
        save_record(&home, &first).unwrap();
        assert_eq!(load_for_sid(&home, "S-1-5-21-0-0-0-1001").unwrap(), first);

        let second = UserSetupRecord {
            op_executable: "custom-op.exe".into(),
            completed_unix_ms: 200,
            ..first
        };
        save_record(&home, &second).unwrap();
        assert_eq!(load_for_sid(&home, "S-1-5-21-0-0-0-1001").unwrap(), second);

        fs::remove_file(home.file_path(USER_SETUP_FILE_NAME)).unwrap();
        fs::remove_dir(&home.0).unwrap();
    }
}
