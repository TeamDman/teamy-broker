use std::env;
use std::fs;
use std::process::Command;
use std::process::Output;
use std::process::Stdio;
use teamy_broker::paths::AppHome;
use teamy_broker::platform::identity;
use teamy_broker::platform::interactive_desktop;
use teamy_broker::platform::user_setup::SetupError;
use teamy_broker::platform::user_setup::USER_SETUP_FILE_NAME;
use teamy_broker::platform::user_setup::USER_SETUP_SCHEMA_VERSION;
use teamy_broker::platform::user_setup::UserSetupRecord;
use uuid::Uuid;

fn run_broker_with_home(home: &AppHome, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_teamy-broker"))
        .args(args)
        .env("TEAMY_BROKER_HOME_DIR", &home.0)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .expect("teamy-broker binary should execute")
}

#[test]
fn serve_and_start_bail_loudly_when_first_time_setup_is_missing() {
    let home = AppHome(env::temp_dir().join(format!("teamy-broker-no-setup-{}", Uuid::new_v4())));
    for args in [
        ["serve"].as_slice(),
        ["start"].as_slice(),
        ["autostart", "--enable"].as_slice(),
    ] {
        let output = run_broker_with_home(&home, args);
        assert!(!output.status.success());
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(
            stderr.contains(SetupError::NotCompleted.message()),
            "expected loud NotCompleted message in stderr for {args:?}, got: {stderr}"
        );
    }
}

#[test]
fn serve_bails_loudly_when_setup_belongs_to_another_user_sid() {
    let home = AppHome(env::temp_dir().join(format!("teamy-broker-other-sid-{}", Uuid::new_v4())));
    home.ensure_dir().unwrap();
    let record = UserSetupRecord {
        schema_version: USER_SETUP_SCHEMA_VERSION,
        user_sid: "S-1-5-21-0-0-0-99999".into(),
        op_executable: "op.exe".into(),
        completed_unix_ms: 1_700_000_000_000,
    };
    let path = home.file_path(USER_SETUP_FILE_NAME);
    fs::write(&path, record.to_json().unwrap()).unwrap();

    let output = run_broker_with_home(&home, &["serve"]);
    fs::remove_file(&path).unwrap();
    fs::remove_dir(&home.0).unwrap();

    assert!(!output.status.success());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        stderr.contains(SetupError::UserMismatch.message()),
        "expected loud UserMismatch message in stderr, got: {stderr}"
    );
}

#[test]
fn setup_rejects_empty_op_executable_with_loud_message() {
    let home = AppHome(env::temp_dir().join(format!("teamy-broker-empty-op-{}", Uuid::new_v4())));
    let output = run_broker_with_home(&home, &["setup", "--op-executable", ""]);
    assert!(!output.status.success());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        stderr.contains(SetupError::OpExecutableMissing.message()),
        "expected loud OpExecutableMissing message in stderr, got: {stderr}"
    );
}

#[test]
fn serve_and_setup_bail_loudly_on_non_interactive_desktop() {
    if interactive_desktop::is_current_interactive_default() {
        return;
    }
    let home =
        AppHome(env::temp_dir().join(format!("teamy-broker-non-interactive-{}", Uuid::new_v4())));
    home.ensure_dir().unwrap();

    let setup_output = run_broker_with_home(&home, &["setup"]);
    assert!(!setup_output.status.success());
    let setup_stderr = String::from_utf8(setup_output.stderr).unwrap();
    assert!(
        setup_stderr.contains(SetupError::NonInteractiveDesktop.message()),
        "expected loud NonInteractiveDesktop on setup, got: {setup_stderr}"
    );

    let record = UserSetupRecord {
        schema_version: USER_SETUP_SCHEMA_VERSION,
        user_sid: identity::sid().unwrap(),
        op_executable: "op.exe".into(),
        completed_unix_ms: 1_700_000_000_000,
    };
    let path = home.file_path(USER_SETUP_FILE_NAME);
    fs::write(&path, record.to_json().unwrap()).unwrap();

    let serve_output = run_broker_with_home(&home, &["serve"]);
    fs::remove_file(&path).unwrap();
    fs::remove_dir(&home.0).unwrap();

    assert!(!serve_output.status.success());
    let serve_stderr = String::from_utf8(serve_output.stderr).unwrap();
    assert!(
        serve_stderr.contains(SetupError::NonInteractiveDesktop.message()),
        "expected loud NonInteractiveDesktop on serve, got: {serve_stderr}"
    );
}
