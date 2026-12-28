use std::env;
use std::process::Command;
use teamy_broker::broker::app_request::AppRequest;
use teamy_broker::broker::app_request::AutostartAction;
use teamy_broker::broker::grants::GrantRevokeScope;
use teamy_broker::broker::purge_scope::PurgeScope;
use teamy_broker::cli::Cli;
use teamy_broker::protocol::Request;
use teamy_broker::protocol::wire;
use tokio::io;
use tokio::io::AsyncWriteExt;
fn parse(args: &[&str]) -> eyre::Result<Cli> {
    figue::Driver::new(
        figue::builder::<Cli>()?
            .cli(|cli| cli.args(args.iter().copied()).strict())
            .build(),
    )
    .run()
    .into_result()
    .map(|output| output.value)
    .map_err(|_redacted_error| eyre::eyre!("invalid CLI"))
}
#[test]
fn all_command_schemas_convert_to_typed_requests() {
    assert!(matches!(
        parse(&["status"]).unwrap().command.into_request().unwrap(),
        AppRequest::Status
    ));
    assert!(matches!(
        parse(&["stop"]).unwrap().command.into_request().unwrap(),
        AppRequest::StopWhenIdle
    ));
    assert!(matches!(
        parse(&["setup"]).unwrap().command.into_request().unwrap(),
        AppRequest::Setup { .. }
    ));
    assert!(matches!(
        parse(&["start"]).unwrap().command.into_request().unwrap(),
        AppRequest::Start { no_tray: false, .. }
    ));
    assert!(matches!(
        parse(&["start", "--no-tray"])
            .unwrap()
            .command
            .into_request()
            .unwrap(),
        AppRequest::Start { no_tray: true, .. }
    ));
    assert!(matches!(
        parse(&["serve"]).unwrap().command.into_request().unwrap(),
        AppRequest::Serve { no_tray: false, .. }
    ));
    assert!(matches!(
        parse(&["serve", "--no-tray"])
            .unwrap()
            .command
            .into_request()
            .unwrap(),
        AppRequest::Serve { no_tray: true, .. }
    ));
    assert!(matches!(
        parse(&["autostart"])
            .unwrap()
            .command
            .into_request()
            .unwrap(),
        AppRequest::Autostart(AutostartAction::Status)
    ));
    assert!(matches!(
        parse(&["autostart", "--enable"])
            .unwrap()
            .command
            .into_request()
            .unwrap(),
        AppRequest::Autostart(AutostartAction::Enable)
    ));
    assert!(matches!(
        parse(&["autostart", "--disable"])
            .unwrap()
            .command
            .into_request()
            .unwrap(),
        AppRequest::Autostart(AutostartAction::Disable)
    ));
    let id = uuid::Uuid::new_v4().to_string();
    let AppRequest::Purge(PurgeScope::Lease(lease_id)) = parse(&["purge", "--lease-id", &id])
        .unwrap()
        .command
        .into_request()
        .unwrap()
    else {
        panic!("single-lease purge expected")
    };
    assert_eq!(lease_id.as_str(), id);
}
#[test]
fn purge_requires_exactly_one_scope_and_invalid_ids_do_not_dispatch() {
    for args in [
        vec!["purge"],
        vec!["purge", "--all", "--lease-id", "invalid"],
        vec!["purge", "--lease-id", "invalid"],
    ] {
        let _ = parse(&args).unwrap().command.into_request().unwrap_err();
    }
    parse(&["purge", "--all"])
        .unwrap()
        .command
        .into_request()
        .unwrap();
}
#[tokio::test]
async fn malformed_and_oversized_wire_data_are_rejected() {
    let (mut writer, mut reader) = io::duplex(100);
    writer.write_u32(16385).await.unwrap();
    let _ = wire::read::<Request, _>(&mut reader).await.unwrap_err();
    let (mut writer, mut reader) = io::duplex(100);
    writer.write_u32(4097).await.unwrap();
    let _ = wire::read_secret(&mut reader).await.unwrap_err();
}

#[test]
fn maintenance_force_is_an_explicit_typed_stop_operation() {
    let request = parse(&["stop", "--force"])
        .unwrap()
        .command
        .into_request()
        .unwrap();
    assert!(matches!(request, AppRequest::StopForce));
}

#[test]
fn pairing_request_conversion_does_not_read_process_stdin() {
    let id = uuid::Uuid::new_v4().to_string();
    let error = parse(&[
        "phone",
        "confirm",
        "--attempt-id",
        &id,
        "--comparison-stdin",
    ])
    .unwrap()
    .command
    .into_request()
    .unwrap_err();
    assert_eq!(error.to_string(), "comparison input required");
}

#[test]
fn opaque_ids_keep_their_wire_spelling_and_invalid_inputs_fail_before_dispatch() {
    let id = uuid::Uuid::new_v4().to_string().to_uppercase();
    let AppRequest::PairingInspect(attempt_id) = parse(&["phone", "inspect", "--attempt-id", &id])
        .unwrap()
        .command
        .into_request()
        .unwrap()
    else {
        panic!("pairing inspection expected")
    };
    assert_eq!(attempt_id.as_str(), id);
    let AppRequest::Cleanup(lease_id) = parse(&["cleanup", "--lease-id", &id])
        .unwrap()
        .command
        .into_request()
        .unwrap()
    else {
        panic!("cleanup expected")
    };
    assert_eq!(lease_id.as_str(), id);
    for args in [
        ["phone", "inspect", "--attempt-id", "invalid"].as_slice(),
        ["phone", "cancel", "--attempt-id", "invalid"].as_slice(),
        [
            "phone",
            "confirm",
            "--attempt-id",
            "invalid",
            "--comparison-stdin",
        ]
        .as_slice(),
        ["cleanup", "--lease-id", "invalid"].as_slice(),
        ["setup", "--op-executable", ""].as_slice(),
        ["start", "--op-executable", ""].as_slice(),
        ["serve", "--op-executable", ""].as_slice(),
        ["autostart", "--enable", "--disable"].as_slice(),
    ] {
        let _ = parse(args)
            .unwrap()
            .command
            .into_request()
            .expect_err("invalid operation input");
    }
}

#[test]
fn phone_configuration_flags_build_requests_without_reading_state() {
    use teamy_broker::cli::output::OutputFormat;

    let java = env::temp_dir().join("synthetic-java.exe");
    let args = [
        "phone",
        "configure",
        "--desktop-ip",
        "100.64.0.1",
        "--phone-ip",
        "100.64.0.2",
        "--desktop-node",
        "test-desktop",
        "--phone-node",
        "test-phone",
        "--tailnet-user",
        "42",
        "--phone-name",
        "phone.invalid.",
        "--java-executable",
        java.to_str().unwrap(),
    ];
    let parsed = parse(&args).unwrap();
    assert!(!format!("{:?}", parsed.command).contains("test-desktop"));
    assert!(matches!(
        parsed.command.into_request().unwrap(),
        AppRequest::PhoneConfig(_)
    ));
    for (position, invalid) in [
        (3, "127.0.0.1"),
        (5, "100.64.0.1"),
        (7, "bad node"),
        (11, "0"),
        (15, "relative-java"),
    ] {
        let mut invalid_args = args;
        invalid_args[position] = invalid;
        drop(
            parse(&invalid_args)
                .unwrap()
                .command
                .into_request()
                .unwrap_err(),
        );
    }
    for args in [
        vec!["phone", "config", "show"],
        vec!["phone", "config", "show", "--show-values"],
        vec!["phone", "config", "show", "--connection-string"],
        vec!["phone", "config", "show", "--connection-string", "--json"],
        vec!["phone", "config", "validate"],
        vec!["phone", "config", "validate", "--json"],
    ] {
        let parsed = parse(&args).unwrap();
        if args.contains(&"--json") {
            assert_eq!(
                parsed
                    .command
                    .effective_output_format(parsed.global_args.output_format)
                    .unwrap(),
                Some(OutputFormat::Json)
            );
        }
        assert!(matches!(
            parsed.command.into_request().unwrap(),
            AppRequest::PhoneConfig(_)
        ));
    }

    // Legacy flat phone-* top-level commands are cleanly removed.
    for legacy in [
        vec!["phone-status"],
        vec!["phone-pair"],
        vec!["phone-config-show"],
        vec!["phone-cosigner-export"],
    ] {
        let _ = parse(&legacy).expect_err("legacy flat phone-* command must be rejected");
    }

    // `phone wizard` validates options cleanly without opening a terminal.
    assert!(matches!(
        parse(&["phone", "wizard", "--no-ui"])
            .unwrap()
            .command
            .into_request()
            .unwrap(),
        AppRequest::PhoneWizard(_)
    ));
    let _ = parse(&["phone", "wizard", "--app-home", "relative-home"])
        .unwrap()
        .command
        .into_request()
        .expect_err("relative --app-home must fail before dispatch");
}

#[test]
fn config_subcommands_convert_to_preferences_requests_and_reject_invalid_inputs() {
    for args in [
        vec!["config", "show"],
        vec!["config", "validate"],
        vec!["config", "reset", "--all"],
        vec!["config", "reset", "--approve-cooldown"],
        vec!["config", "reset", "--deny-cooldown"],
        vec!["config", "reset", "--suppress-fullscreen"],
        vec!["config", "set", "--approve-cooldown-seconds", "3"],
        vec!["config", "set", "--approve-cooldown-secs", "0"],
        vec!["config", "set", "--deny-cooldown-seconds", "1"],
        vec!["config", "set", "--deny-cooldown-secs", "59"],
        vec!["config", "set", "--suppress-fullscreen", "true"],
        vec!["config", "set", "--suppress-fullscreen", "false"],
        vec![
            "config",
            "set",
            "--approve-cooldown-seconds",
            "4",
            "--deny-cooldown-seconds",
            "2",
        ],
    ] {
        assert!(matches!(
            parse(&args).unwrap().command.into_request().unwrap(),
            AppRequest::Preferences(_)
        ));
    }

    for invalid in [
        vec!["config", "set"],
        vec!["config", "set", "--approve-cooldown-seconds", "60"],
        vec!["config", "set", "--deny-cooldown-seconds", "60"],
        vec!["config", "show", "--app-home", "relative-home"],
        vec!["config", "validate", "--app-home", "relative-home"],
        vec!["config", "reset"],
        vec!["config", "reset", "--no-approve-cooldown"],
        vec!["config", "reset", "--all", "--approve-cooldown"],
        vec!["config", "reset", "--all", "--app-home", "relative-home"],
        vec![
            "config",
            "set",
            "--approve-cooldown-seconds",
            "3",
            "--app-home",
            "relative-home",
        ],
        vec!["config", "set", "--max-grant-duration-seconds", "604801"],
    ] {
        let _ = parse(&invalid)
            .unwrap()
            .command
            .into_request()
            .expect_err("invalid config request must fail before dispatch");
    }
}

#[test]
fn grants_subcommands_convert_to_typed_requests_and_reject_conflicting_or_invalid_ids() {
    assert!(matches!(
        parse(&["grants", "list"])
            .unwrap()
            .command
            .into_request()
            .unwrap(),
        AppRequest::GrantsList
    ));
    assert!(matches!(
        parse(&["grants", "revoke", "--all"])
            .unwrap()
            .command
            .into_request()
            .unwrap(),
        AppRequest::GrantsRevoke(GrantRevokeScope::All)
    ));
    let id = uuid::Uuid::new_v4().to_string();
    let AppRequest::GrantsShow(show_id) = parse(&["grants", "show", &id])
        .unwrap()
        .command
        .into_request()
        .unwrap()
    else {
        panic!("single-grant show expected");
    };
    assert_eq!(show_id.as_str(), id);
    let AppRequest::GrantsRevoke(GrantRevokeScope::Grant(grant_id)) =
        parse(&["grants", "revoke", "--id", &id])
            .unwrap()
            .command
            .into_request()
            .unwrap()
    else {
        panic!("single-grant revoke expected");
    };
    assert_eq!(grant_id.as_str(), id);

    for invalid in [
        vec!["grants", "show", "not-a-uuid"],
        vec!["grants", "revoke"],
        vec!["grants", "revoke", "--all", "--id", &id],
        vec!["grants", "revoke", "--id", "not-a-uuid"],
    ] {
        let _ = parse(&invalid)
            .unwrap()
            .command
            .into_request()
            .expect_err("invalid grants argument must fail before dispatch");
    }

    let grants_help = Command::new(env!("CARGO_BIN_EXE_teamy-broker"))
        .args(["grants", "--help"])
        .output()
        .expect("grants --help should run");
    assert!(grants_help.status.success());
    let help_text = String::from_utf8(grants_help.stdout).unwrap();
    assert!(help_text.contains("list"), "{help_text}");
    assert!(help_text.contains("show"), "{help_text}");
    assert!(help_text.contains("revoke"), "{help_text}");

    let show_help = Command::new(env!("CARGO_BIN_EXE_teamy-broker"))
        .args(["grants", "show", "--help"])
        .output()
        .expect("grants show --help should run");
    assert!(show_help.status.success());
    let show_text = String::from_utf8(show_help.stdout).unwrap();
    assert!(show_text.to_lowercase().contains("id"), "{show_text}");

    let revoke_help = Command::new(env!("CARGO_BIN_EXE_teamy-broker"))
        .args(["grants", "revoke", "--help"])
        .output()
        .expect("grants revoke --help should run");
    assert!(revoke_help.status.success());
    let revoke_text = String::from_utf8(revoke_help.stdout).unwrap();
    assert!(revoke_text.contains("--all"), "{revoke_text}");
    assert!(revoke_text.contains("--id"), "{revoke_text}");
}

#[test]
fn signing_profile_cli_schemas_validate_inputs_before_dispatch() {
    for valid in [
        vec!["signing-profile", "show"],
        vec!["signing-profile", "clear"],
        vec![
            "signing-profile",
            "set",
            "--account",
            "synthetic-account",
            "--app-signing-pfx-ref",
            "op://Synthetic/AppSigning/pfx_base64",
            "--service-update-label",
            "teamy-software / Teamy Service Update Signing",
            "--app-signing-label",
            "teamy-software / Teamy App & Script Signing",
            "--android-signing-label",
            "teamy-software / Teamy Broker Android Release Signing",
        ],
        vec![
            "signing-profile",
            "set",
            "--android-signing-keystore-ref",
            "op://Synthetic/AndroidSigning/keystore_base64",
            "--android-signing-passphrase-ref",
            "op://Synthetic/AndroidSigning/keystore_passphrase",
            "--android-signing-alias",
            "teamy-broker-release",
            "--android-signing-cert-sha256",
            "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
            "--android-sdk-root",
            r"C:\Tools\Android\Sdk",
            "--java-bin",
            r"C:\Tools\Jdk\bin",
        ],
    ] {
        assert!(matches!(
            parse(&valid).unwrap().command.into_request().unwrap(),
            AppRequest::SigningProfile(_)
        ));
    }

    for invalid in [
        vec!["signing-profile", "set"],
        vec!["signing-profile", "set", "--timestamp-url", "http://bad"],
        vec![
            "signing-profile",
            "set",
            "--android-signing-cert-sha256",
            "not-hex",
        ],
        vec![
            "signing-profile",
            "set",
            "--android-sdk-root",
            r"relative\sdk",
        ],
    ] {
        let _ = parse(&invalid)
            .unwrap()
            .command
            .into_request()
            .expect_err("invalid signing-profile input must fail before dispatch");
    }
}

#[test]
fn sign_apk_cli_schemas_validate_apk_paths_and_flags_before_dispatch() {
    let input = env::temp_dir().join("synthetic-aligned.apk");
    let output = env::temp_dir().join("synthetic-release.apk");
    let input_str = input.to_str().unwrap();
    let output_str = output.to_str().unwrap();
    let sha = "a".repeat(64);

    for valid in [
        vec![
            "sign-apk",
            input_str,
            "--target-app",
            "teamy-broker-android",
            "--purpose",
            "Sign Android release APK",
        ],
        vec![
            "sign-apk",
            input_str,
            "--out",
            output_str,
            "--target-app",
            "teamy-broker-android",
            "--purpose",
            "Sign Android release APK",
            "--alias",
            "teamy-broker-release",
            "--expected-signer-sha256",
            &sha,
        ],
    ] {
        assert!(matches!(
            parse(&valid).unwrap().command.into_request().unwrap(),
            AppRequest::SignApk(_)
        ));
    }

    let wrong_ext = env::temp_dir().join("not-an-apk.exe");
    for invalid in [
        vec![
            "sign-apk",
            wrong_ext.to_str().unwrap(),
            "--target-app",
            "teamy-broker-android",
            "--purpose",
            "Wrong extension",
        ],
        vec![
            "sign-apk",
            input_str,
            "--out",
            wrong_ext.to_str().unwrap(),
            "--target-app",
            "teamy-broker-android",
            "--purpose",
            "Wrong output extension",
        ],
        vec![
            "sign-apk",
            input_str,
            "--target-app",
            "teamy-broker-android",
            "--purpose",
            "Bad signer sha",
            "--expected-signer-sha256",
            "short",
        ],
        vec![
            "sign-apk",
            input_str,
            "--target-app",
            "teamy-broker-android",
            "--purpose",
            "Dash alias",
            "--alias",
            "-bad",
        ],
    ] {
        let _ = parse(&invalid)
            .unwrap()
            .command
            .into_request()
            .expect_err("invalid sign-apk input must fail before dispatch");
    }
}

#[test]
fn sign_cli_schemas_validate_tiers_and_manifest_flags_before_dispatch() {
    let artifact = env::temp_dir().join("synthetic-sign-target.exe");
    let manifest = env::temp_dir().join("synthetic-manifest.json");
    let artifact_str = artifact.to_str().unwrap();
    let manifest_str = manifest.to_str().unwrap();

    for valid in [
        vec![
            "sign",
            artifact_str,
            "--tier",
            "app-code-signing",
            "--target-app",
            "teamy-mover",
            "--purpose",
            "Sign release build",
        ],
        vec![
            "sign",
            artifact_str,
            "--tier",
            "privileged-service-update",
            "--target-app",
            "teamy-mft-daemon",
            "--purpose",
            "Sign daemon build",
            "--manifest-out",
            manifest_str,
            "--app-version",
            "0.2.0",
            "--git-revision",
            "abcdef12",
            "--update-sequence",
            "1",
        ],
    ] {
        assert!(matches!(
            parse(&valid).unwrap().command.into_request().unwrap(),
            AppRequest::SignArtifact(_)
        ));
    }

    for invalid in [
        vec![
            "sign",
            artifact_str,
            "--tier",
            "app-code-signing",
            "--target-app",
            "teamy-mover",
            "--purpose",
            "Manifest disallowed on Tier 2",
            "--manifest-out",
            manifest_str,
            "--app-version",
            "0.2.0",
            "--git-revision",
            "abcdef12",
            "--update-sequence",
            "1",
        ],
        vec![
            "sign",
            artifact_str,
            "--tier",
            "privileged-service-update",
            "--target-app",
            "teamy-mft-daemon",
            "--purpose",
            "Missing manifest metadata",
            "--manifest-out",
            manifest_str,
        ],
        vec![
            "sign",
            artifact_str,
            "--tier",
            "privileged-service-update",
            "--target-app",
            "teamy-mft-daemon",
            "--purpose",
            "Dangling app-version without manifest-out",
            "--app-version",
            "0.2.0",
        ],
    ] {
        let _ = parse(&invalid)
            .unwrap()
            .command
            .into_request()
            .expect_err("invalid sign input must fail before dispatch");
    }

    // `standard-secret` must be rejected at CLI parse time for `sign --tier`.
    let _ = parse(&[
        "sign",
        artifact_str,
        "--tier",
        "standard-secret",
        "--target-app",
        "teamy-mover",
        "--purpose",
        "Rejected tier",
    ])
    .unwrap_err();
}

#[test]
fn phone_cosign_cli_schemas_validate_paths_and_json_flag_before_dispatch() {
    use teamy_broker::cli::output::OutputFormat;

    let manifest = env::temp_dir().join("synthetic-cosign-manifest.json");
    let cosig = env::temp_dir().join("synthetic-cosign.sig");
    let manifest_str = manifest.to_str().unwrap();
    let cosig_str = cosig.to_str().unwrap();

    // `phone cosigner export` supports `--json` and rejects conflicting `--output-format text`.
    let export_cli = parse(&["phone", "cosigner", "export", "--json"]).unwrap();
    assert_eq!(
        export_cli
            .command
            .effective_output_format(export_cli.global_args.output_format)
            .unwrap(),
        Some(OutputFormat::Json)
    );
    assert!(matches!(
        export_cli.command.into_request().unwrap(),
        AppRequest::PhoneCosignerExport
    ));

    let conflicting_export = parse(&[
        "--output-format",
        "text",
        "phone",
        "cosigner",
        "export",
        "--json",
    ])
    .unwrap();
    let _ = conflicting_export
        .command
        .effective_output_format(conflicting_export.global_args.output_format)
        .expect_err("--json must conflict with --output-format text");

    // `phone cosigner sign` validates paths and `--json`.
    let cosign_cli = parse(&[
        "phone",
        "cosigner",
        "sign",
        "--manifest",
        manifest_str,
        "--cosignature-out",
        cosig_str,
        "--json",
    ])
    .unwrap();
    assert_eq!(
        cosign_cli
            .command
            .effective_output_format(cosign_cli.global_args.output_format)
            .unwrap(),
        Some(OutputFormat::Json)
    );
    assert!(matches!(
        cosign_cli.command.into_request().unwrap(),
        AppRequest::PhoneCosignManifest(_)
    ));
}

#[test]
fn sign_phone_cosign_flags_validate_tier_and_manifest_requirements() {
    let artifact = env::temp_dir().join("synthetic-cosign-target.exe");
    let manifest = env::temp_dir().join("synthetic-cosign-manifest.json");
    let cosig = env::temp_dir().join("synthetic-cosign.sig");
    let artifact_str = artifact.to_str().unwrap();
    let manifest_str = manifest.to_str().unwrap();
    let cosig_str = cosig.to_str().unwrap();

    // `sign --phone-cosign` valid with Tier 1 + `--manifest-out`.
    let sign_cosign = parse(&[
        "sign",
        artifact_str,
        "--tier",
        "privileged-service-update",
        "--target-app",
        "teamy-mft-daemon",
        "--purpose",
        "Sign and co-sign daemon build",
        "--manifest-out",
        manifest_str,
        "--app-version",
        "0.2.0",
        "--git-revision",
        "abcdef12",
        "--update-sequence",
        "1",
        "--phone-cosign",
        "--cosignature-out",
        cosig_str,
    ])
    .unwrap();
    assert!(matches!(
        sign_cosign.command.into_request().unwrap(),
        AppRequest::SignArtifact(_)
    ));

    // Invalid combinations fail closed before dispatch.
    for invalid in [
        vec![
            "sign",
            artifact_str,
            "--tier",
            "privileged-service-update",
            "--target-app",
            "teamy-mft-daemon",
            "--purpose",
            "Missing manifest-out for phone-cosign",
            "--phone-cosign",
        ],
        vec![
            "sign",
            artifact_str,
            "--tier",
            "app-code-signing",
            "--target-app",
            "teamy-mover",
            "--purpose",
            "Tier 2 cannot phone-cosign",
            "--phone-cosign",
        ],
        vec![
            "sign",
            artifact_str,
            "--tier",
            "privileged-service-update",
            "--target-app",
            "teamy-mft-daemon",
            "--purpose",
            "cosignature-out without phone-cosign",
            "--manifest-out",
            manifest_str,
            "--app-version",
            "0.2.0",
            "--git-revision",
            "abcdef12",
            "--update-sequence",
            "1",
            "--cosignature-out",
            cosig_str,
        ],
    ] {
        let _ = parse(&invalid)
            .unwrap()
            .command
            .into_request()
            .expect_err("invalid sign phone-cosign flag combination must fail");
    }
}
