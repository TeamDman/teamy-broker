use std::env;
use std::fs;
use std::process::Command;
use std::process::Output;
use teamy_broker::broker::preferences::PreferencesReport;
use teamy_broker::broker::preferences::PreferencesSource;
use teamy_broker::broker::preferences::USER_PREFERENCES_FILE_NAME;
use teamy_broker::broker::preferences::UserPreferences;
use teamy_broker::paths::APP_HOME_ENV_VAR;
use teamy_broker::paths::AppHome;
use uuid::Uuid;

struct HomeGuard(AppHome);

impl HomeGuard {
    fn new(label: &str) -> Self {
        Self(AppHome(
            env::temp_dir().join(format!("teamy-broker-{label}-{}", Uuid::new_v4())),
        ))
    }

    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_teamy-broker"))
            .env(APP_HOME_ENV_VAR, &self.0.0)
            .args(args)
            .output()
            .expect("teamy-broker binary should run")
    }
}

impl Drop for HomeGuard {
    fn drop(&mut self) {
        if let Ok(entries) = fs::read_dir(&self.0.0) {
            for entry in entries.flatten() {
                let _ = fs::remove_file(entry.path());
            }
        }
        let _ = fs::remove_dir(&self.0.0);
    }
}

fn parse_report(output: &Output) -> PreferencesReport {
    assert!(
        output.status.success(),
        "expected success, got status={:?}, stderr={}",
        output.status.code(),
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout.clone()).expect("UTF-8 stdout");
    let report: PreferencesReport =
        facet_json::from_str(&stdout).expect("valid PreferencesReport JSON");
    let expected = match report.source {
        PreferencesSource::Default => r#""default""#,
        PreferencesSource::File => r#""file""#,
    };
    assert!(stdout.contains(expected));
    report
}

#[test]
fn config_cli_manages_isolated_homes_and_dialog_loader_reads_saved_cooldowns() {
    let first = HomeGuard::new("prefs-cli-first");
    let second = HomeGuard::new("prefs-cli-second");

    // Defaults require no file and create no files on show/validate.
    let shown = parse_report(&first.run(&["--output-format", "json", "config", "show"]));
    assert_eq!(shown.schema_version, 1);
    assert_eq!(shown.source, PreferencesSource::Default);
    assert!(!shown.changed);
    assert_eq!(shown.approve_cooldown_seconds, 3);
    assert_eq!(shown.deny_cooldown_seconds, 1);
    assert!(shown.suppress_desktop_dialog_in_fullscreen);
    assert!(shown.default_suppress_desktop_dialog_in_fullscreen);
    assert!(shown.auto_route_to_connected_phone);
    assert!(shown.default_auto_route_to_connected_phone);
    assert!(shown.applies_on_next_dialog);
    assert!(!first.0.0.exists());

    let validated = parse_report(&first.run(&["--output-format", "json", "config", "validate"]));
    assert_eq!(validated, shown);
    assert!(!first.0.0.exists());

    // Set approve and deny cooldowns using short aliases in first home.
    let set_first = parse_report(&first.run(&[
        "--output-format",
        "json",
        "config",
        "set",
        "--approve-cooldown-secs",
        "2",
        "--deny-cooldown-secs",
        "0",
        "--max-grant-duration-secs",
        "14400",
        "--suppress-fullscreen",
        "false",
        "--auto-route-phone",
        "false",
    ]));
    assert_eq!(set_first.source, PreferencesSource::File);
    assert!(set_first.changed);
    assert_eq!(set_first.approve_cooldown_seconds, 2);
    assert_eq!(set_first.deny_cooldown_seconds, 0);
    assert_eq!(set_first.max_grant_duration_seconds, 14_400);
    assert!(!set_first.suppress_desktop_dialog_in_fullscreen);
    assert!(!set_first.auto_route_to_connected_phone);

    // Dialog preference loader immediately observes the CLI-saved cooldowns, max grant duration, fullscreen guard, and phone auto-route.
    let loaded = UserPreferences::load_for_dialog_in(&first.0);
    assert_eq!(loaded.approval_cooldowns.approve_seconds(), 2);
    assert_eq!(loaded.approval_cooldowns.deny_seconds(), 0);
    assert_eq!(loaded.max_grant_duration.as_u64(), 14_400);
    assert!(!loaded.suppress_desktop_dialog_in_fullscreen);
    assert!(!loaded.auto_route_to_connected_phone);

    // Configure second home via --app-home and prove first home stays untouched.
    let set_second = parse_report(&first.run(&[
        "--output-format",
        "json",
        "config",
        "set",
        "--app-home",
        second.0.0.to_str().unwrap(),
        "--approve-cooldown-seconds",
        "5",
        "--deny-cooldown-seconds",
        "2",
    ]));
    assert_eq!(set_second.approve_cooldown_seconds, 5);
    assert_eq!(set_second.deny_cooldown_seconds, 2);

    let first_after = parse_report(&first.run(&["--output-format", "json", "config", "show"]));
    assert_eq!(first_after.approve_cooldown_seconds, 2);
    assert_eq!(first_after.deny_cooldown_seconds, 0);

    // Reset restores defaults and removes preferences.json.
    let reset_first =
        parse_report(&first.run(&["--output-format", "json", "config", "reset", "--all"]));
    assert_eq!(reset_first.source, PreferencesSource::Default);
    assert!(reset_first.changed);
    assert_eq!(reset_first.approve_cooldown_seconds, 3);
    assert_eq!(reset_first.deny_cooldown_seconds, 1);
    assert!(reset_first.suppress_desktop_dialog_in_fullscreen);
    assert!(reset_first.auto_route_to_connected_phone);
    assert!(!first.0.file_path(USER_PREFERENCES_FILE_NAME).exists());
}

#[test]
fn config_cli_rejects_invalid_range_empty_set_and_corrupt_files_with_actionable_errors() {
    let home = HomeGuard::new("prefs-cli-errors");

    let out_of_range = home.run(&["config", "set", "--approve-cooldown-seconds", "60"]);
    assert!(!out_of_range.status.success());
    let stderr = String::from_utf8(out_of_range.stderr).unwrap();
    assert!(
        stderr.contains("Approval and deny cooldowns must be between 0 and 59 seconds"),
        "{stderr}"
    );
    assert!(!home.0.0.exists());

    let empty = home.run(&["config", "set"]);
    assert!(!empty.status.success());
    let stderr = String::from_utf8(empty.stderr).unwrap();
    assert!(
        stderr.contains("Specify at least one preference to update"),
        "{stderr}"
    );

    home.0.ensure_dir().unwrap();
    fs::write(home.0.file_path(USER_PREFERENCES_FILE_NAME), b"{not-json").unwrap();

    let invalid = home.run(&["config", "validate"]);
    assert!(!invalid.status.success());
    let stderr = String::from_utf8(invalid.stderr).unwrap();
    assert!(
        stderr.contains("Preferences file is invalid or uses an unsupported schema"),
        "{stderr}"
    );

    // Reset recovers cleanly from a corrupted preferences file.
    let recovered =
        parse_report(&home.run(&["--output-format", "json", "config", "reset", "--all"]));
    assert_eq!(recovered.source, PreferencesSource::Default);
    assert!(recovered.changed);
}

#[test]
fn config_help_exposes_subcommands_and_flags_without_side_effects() {
    let home = HomeGuard::new("prefs-cli-help");
    let log_file = home.0.file_path("must-not-be-created.ndjson");

    let config_help = Command::new(env!("CARGO_BIN_EXE_teamy-broker"))
        .env(APP_HOME_ENV_VAR, &home.0.0)
        .args(["--log-file"])
        .arg(&log_file)
        .args(["config", "--help"])
        .output()
        .expect("config --help should run");
    assert!(config_help.status.success());
    let text = String::from_utf8(config_help.stdout).unwrap();
    for expected in ["show", "set", "reset", "validate"] {
        assert!(text.contains(expected), "{text}");
    }

    let set_help = Command::new(env!("CARGO_BIN_EXE_teamy-broker"))
        .env(APP_HOME_ENV_VAR, &home.0.0)
        .args(["config", "set", "--help"])
        .output()
        .expect("config set --help should run");
    assert!(set_help.status.success());
    let text = String::from_utf8(set_help.stdout).unwrap();
    for expected in [
        "--approve-cooldown-seconds",
        "approve-cooldown-secs",
        "--deny-cooldown-seconds",
        "deny-cooldown-secs",
        "--max-grant-duration-seconds",
        "max-grant-duration-secs",
        "--suppress-fullscreen",
        "--auto-route-phone",
        "--app-home",
    ] {
        assert!(text.contains(expected), "{text}");
    }
    assert!(!home.0.0.exists(), "help must create no files");
}

#[test]
fn unknown_keys_and_invalid_reset_selections_preserve_the_document() {
    let home = HomeGuard::new("strict");
    home.0.ensure_dir().unwrap();
    let path = home.0.file_path(USER_PREFERENCES_FILE_NAME);
    let document = r#"{"schema_version":1,"approve_cooldown_seconds":5,"deny_cooldown_seconds":2,"approve_cooldown_secs":0}"#;
    fs::write(&path, document).unwrap();
    for (args, message) in [
        (vec!["config", "show"], "Preferences file is invalid"),
        (vec!["config", "validate"], "Preferences file is invalid"),
        (vec!["config", "reset"], "Specify --all"),
        (
            vec!["config", "reset", "--no-approve-cooldown"],
            "Specify --all",
        ),
        (
            vec!["config", "reset", "--all", "--approve-cooldown"],
            "Use --all alone",
        ),
    ] {
        let output = home.run(&args);
        assert!(!output.status.success());
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains(message), "{stderr}");
        assert_eq!(fs::read_to_string(&path).unwrap(), document);
    }
    let all_individual = home.run(&[
        "config",
        "reset",
        "--approve-cooldown",
        "--deny-cooldown",
        "--max-grant-duration",
        "--max-app-signing-grant-duration",
        "--max-service-update-grant-duration",
        "--suppress-fullscreen",
        "--auto-route-phone",
    ]);
    assert!(all_individual.status.success());
    assert!(!path.exists());
}
