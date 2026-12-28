use super::*;
use crate::broker::preferences::PreferencesSource;
use crate::broker::preferences::USER_PREFERENCES_FILE_NAME;
use std::env;
use std::fs;
use std::fs::OpenOptions;
use std::os::windows::fs::OpenOptionsExt;
use uuid::Uuid;

struct HomeFixture(AppHome);

impl HomeFixture {
    fn new() -> Self {
        Self(AppHome(
            env::temp_dir().join(format!("teamy-broker-prefs-test-{}", Uuid::new_v4())),
        ))
    }

    fn path(&self) -> PathBuf {
        self.0.0.clone()
    }

    fn file(&self) -> PathBuf {
        self.0.file_path(USER_PREFERENCES_FILE_NAME)
    }
}

impl Drop for HomeFixture {
    fn drop(&mut self) {
        if let Ok(entries) = fs::read_dir(&self.0.0) {
            for entry in entries.flatten() {
                let _ = fs::remove_file(entry.path());
            }
        }
        let _ = fs::remove_dir(&self.0.0);
    }
}

fn set_cooldowns(
    approve: Option<u64>,
    deny: Option<u64>,
    max_grant: Option<u64>,
) -> PreferencesAction {
    PreferencesAction::Set {
        approve_cooldown_seconds: approve.map(|v| ApprovalCooldownSeconds::try_from(v).unwrap()),
        deny_cooldown_seconds: deny.map(|v| ApprovalCooldownSeconds::try_from(v).unwrap()),
        max_grant_duration_seconds: max_grant
            .map(|v| MaxGrantDurationSeconds::try_from(v).unwrap()),
        max_app_signing_grant_duration_seconds: None,
        max_service_update_grant_duration_seconds: None,
        suppress_desktop_dialog_in_fullscreen: None,
    }
}

#[test]
fn isolated_homes_configure_independently_and_preserve_partial_updates() {
    let first = HomeFixture::new();
    let second = HomeFixture::new();

    let default_report = PreferencesRequest::new(Some(first.path()), PreferencesAction::Show)
        .unwrap()
        .invoke()
        .unwrap();
    assert_eq!(default_report.source, PreferencesSource::Default);
    assert_eq!(default_report.approve_cooldown_seconds, 3);
    assert_eq!(default_report.deny_cooldown_seconds, 1);
    assert!(!default_report.changed);
    assert!(default_report.applies_on_next_dialog);

    // Update approve only in first home; deny and max_grant_duration stay at defaults.
    let updated = PreferencesRequest::new(Some(first.path()), set_cooldowns(Some(4), None, None))
        .unwrap()
        .invoke()
        .unwrap();
    assert_eq!(updated.source, PreferencesSource::File);
    assert!(updated.changed);
    assert_eq!(updated.approve_cooldown_seconds, 4);
    assert_eq!(updated.deny_cooldown_seconds, 1);
    assert_eq!(
        updated.max_grant_duration_seconds,
        MaxGrantDurationSeconds::DEFAULT_SECONDS
    );

    // Re-applying identical value is idempotent.
    let repeat = PreferencesRequest::new(Some(first.path()), set_cooldowns(Some(4), None, None))
        .unwrap()
        .invoke()
        .unwrap();
    assert!(!repeat.changed);
    assert_eq!(repeat.approve_cooldown_seconds, 4);
    assert_eq!(repeat.deny_cooldown_seconds, 1);

    // Configure second home with different values and prove first home is untouched.
    let second_set = PreferencesRequest::new(
        Some(second.path()),
        PreferencesAction::Set {
            approve_cooldown_seconds: Some(ApprovalCooldownSeconds::try_from(0).unwrap()),
            deny_cooldown_seconds: Some(ApprovalCooldownSeconds::try_from(2).unwrap()),
            max_grant_duration_seconds: Some(MaxGrantDurationSeconds::try_from(14_400).unwrap()),
            max_app_signing_grant_duration_seconds: Some(
                MaxAppSigningGrantDurationSeconds::try_from(3_600).unwrap(),
            ),
            max_service_update_grant_duration_seconds: Some(
                MaxServiceUpdateGrantDurationSeconds::try_from(600).unwrap(),
            ),
            suppress_desktop_dialog_in_fullscreen: Some(false),
        },
    )
    .unwrap()
    .invoke()
    .unwrap();
    assert!(second_set.changed);
    assert_eq!(second_set.approve_cooldown_seconds, 0);
    assert_eq!(second_set.deny_cooldown_seconds, 2);
    assert_eq!(second_set.max_grant_duration_seconds, 14_400);
    assert_eq!(second_set.max_app_signing_grant_duration_seconds, 3_600);
    assert_eq!(second_set.max_service_update_grant_duration_seconds, 600);
    assert!(!second_set.suppress_desktop_dialog_in_fullscreen);

    let first_check = PreferencesRequest::new(Some(first.path()), PreferencesAction::Show)
        .unwrap()
        .invoke()
        .unwrap();
    assert_eq!(first_check.approve_cooldown_seconds, 4);
    assert_eq!(first_check.deny_cooldown_seconds, 1);
    assert!(first_check.suppress_desktop_dialog_in_fullscreen);

    // Partial reset on second home resets approve, deny, signing caps, and fullscreen suppression while keeping max_grant_duration.
    let partial_reset = PreferencesRequest::new(
        Some(second.path()),
        PreferencesAction::Reset(PreferencesResetScope::Selected {
            approve: true,
            deny: true,
            max_grant_duration: false,
            max_app_signing_grant_duration: true,
            max_service_update_grant_duration: true,
            suppress_desktop_dialog_in_fullscreen: true,
        }),
    )
    .unwrap()
    .invoke()
    .unwrap();
    assert!(partial_reset.changed);
    assert_eq!(partial_reset.source, PreferencesSource::File);
    assert_eq!(partial_reset.approve_cooldown_seconds, 3);
    assert_eq!(partial_reset.deny_cooldown_seconds, 1);
    assert_eq!(partial_reset.max_grant_duration_seconds, 14_400);
    assert_eq!(
        partial_reset.max_app_signing_grant_duration_seconds,
        MaxAppSigningGrantDurationSeconds::DEFAULT_SECONDS
    );
    assert_eq!(
        partial_reset.max_service_update_grant_duration_seconds,
        MaxServiceUpdateGrantDurationSeconds::DEFAULT_SECONDS
    );
    assert!(partial_reset.suppress_desktop_dialog_in_fullscreen);

    // Resetting the remaining customized field removes preferences.json cleanly.
    let final_reset = PreferencesRequest::new(
        Some(second.path()),
        PreferencesAction::Reset(PreferencesResetScope::MaxGrantDuration),
    )
    .unwrap()
    .invoke()
    .unwrap();
    assert!(final_reset.changed);
    assert_eq!(final_reset.source, PreferencesSource::Default);
    assert!(!second.file().exists());
}

#[test]
fn suppress_fullscreen_defaults_true_toggles_and_resets_individually() {
    let home = HomeFixture::new();
    let initial = PreferencesRequest::new(Some(home.path()), PreferencesAction::Show)
        .unwrap()
        .invoke()
        .unwrap();
    assert!(initial.suppress_desktop_dialog_in_fullscreen);
    assert!(initial.default_suppress_desktop_dialog_in_fullscreen);

    let disabled = PreferencesRequest::new(
        Some(home.path()),
        PreferencesAction::Set {
            approve_cooldown_seconds: None,
            deny_cooldown_seconds: None,
            max_grant_duration_seconds: None,
            max_app_signing_grant_duration_seconds: None,
            max_service_update_grant_duration_seconds: None,
            suppress_desktop_dialog_in_fullscreen: Some(false),
        },
    )
    .unwrap()
    .invoke()
    .unwrap();
    assert!(disabled.changed);
    assert_eq!(disabled.source, PreferencesSource::File);
    assert!(!disabled.suppress_desktop_dialog_in_fullscreen);

    let reset = PreferencesRequest::new(
        Some(home.path()),
        PreferencesAction::Reset(PreferencesResetScope::SuppressDesktopDialogInFullscreen),
    )
    .unwrap()
    .invoke()
    .unwrap();
    assert!(reset.changed);
    assert_eq!(reset.source, PreferencesSource::Default);
    assert!(reset.suppress_desktop_dialog_in_fullscreen);
    assert!(!home.file().exists());
}

#[test]
fn invalid_preferences_fail_show_validate_set_and_recover_via_full_reset() {
    let fixture = HomeFixture::new();
    fixture.0.ensure_dir().unwrap();
    fs::write(fixture.file(), b"{invalid").unwrap();

    for action in [
        PreferencesAction::Show,
        PreferencesAction::Validate,
        PreferencesAction::Set {
            approve_cooldown_seconds: Some(ApprovalCooldownSeconds::try_from(2).unwrap()),
            deny_cooldown_seconds: None,
            max_grant_duration_seconds: None,
            max_app_signing_grant_duration_seconds: None,
            max_service_update_grant_duration_seconds: None,
            suppress_desktop_dialog_in_fullscreen: None,
        },
        PreferencesAction::Reset(PreferencesResetScope::Approve),
    ] {
        let error = PreferencesRequest::new(Some(fixture.path()), action)
            .unwrap()
            .invoke()
            .unwrap_err();
        assert_eq!(
            error.downcast_ref::<PreferencesError>(),
            Some(&PreferencesError::InvalidPreferences)
        );
    }

    // Full reset clears the invalid file cleanly.
    let recovered = PreferencesRequest::new(
        Some(fixture.path()),
        PreferencesAction::Reset(PreferencesResetScope::All),
    )
    .unwrap()
    .invoke()
    .unwrap();
    assert!(recovered.changed);
    assert_eq!(recovered.source, PreferencesSource::Default);
    assert!(!fixture.file().exists());
}

#[test]
fn failed_atomic_replacement_preserves_original_and_cleans_staging() {
    let fixture = HomeFixture::new();
    PreferencesRequest::new(
        Some(fixture.path()),
        PreferencesAction::Set {
            approve_cooldown_seconds: Some(ApprovalCooldownSeconds::try_from(5).unwrap()),
            deny_cooldown_seconds: Some(ApprovalCooldownSeconds::try_from(2).unwrap()),
            max_grant_duration_seconds: None,
            max_app_signing_grant_duration_seconds: None,
            max_service_update_grant_duration_seconds: None,
            suppress_desktop_dialog_in_fullscreen: None,
        },
    )
    .unwrap()
    .invoke()
    .unwrap();
    let before = fs::read(fixture.file()).unwrap();
    // Allow shared reads so load succeeds, while blocking delete/replace on MoveFileExW.
    let locked = OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(fixture.file())
        .unwrap();
    let error = PreferencesRequest::new(
        Some(fixture.path()),
        PreferencesAction::Set {
            approve_cooldown_seconds: Some(ApprovalCooldownSeconds::try_from(1).unwrap()),
            deny_cooldown_seconds: None,
            max_grant_duration_seconds: None,
            max_app_signing_grant_duration_seconds: None,
            max_service_update_grant_duration_seconds: None,
            suppress_desktop_dialog_in_fullscreen: None,
        },
    )
    .unwrap()
    .invoke()
    .unwrap_err();
    drop(locked);
    assert_eq!(
        error.downcast_ref::<PreferencesError>(),
        Some(&PreferencesError::PublicationFailed)
    );
    assert_eq!(fs::read(fixture.file()).unwrap(), before);
    assert_eq!(fs::read_dir(&fixture.0.0).unwrap().count(), 1);
}

#[test]
fn request_construction_rejects_relative_home_and_empty_set_without_io() {
    let relative =
        PreferencesRequest::new(Some(PathBuf::from("relative")), PreferencesAction::Show)
            .unwrap_err();
    assert_eq!(
        relative.downcast_ref::<PreferencesError>(),
        Some(&PreferencesError::RelativeHome)
    );

    let empty_set = PreferencesRequest::new(
        None,
        PreferencesAction::Set {
            approve_cooldown_seconds: None,
            deny_cooldown_seconds: None,
            max_grant_duration_seconds: None,
            max_app_signing_grant_duration_seconds: None,
            max_service_update_grant_duration_seconds: None,
            suppress_desktop_dialog_in_fullscreen: None,
        },
    )
    .unwrap_err();
    assert_eq!(
        empty_set.downcast_ref::<PreferencesError>(),
        Some(&PreferencesError::NoSettingsSpecified)
    );
}

#[test]
fn locked_file_and_invalid_documents_have_distinct_errors() {
    let fixture = HomeFixture::new();
    fixture.0.ensure_dir().unwrap();
    let failure = || {
        PreferencesRequest::load(&fixture.0)
            .unwrap_err()
            .downcast::<PreferencesError>()
            .unwrap()
    };
    for invalid in [
        "{broken",
        r#"{"schema_version":2,"approve_cooldown_seconds":3,"deny_cooldown_seconds":1}"#,
        r#"{"schema_version":1,"approve_cooldown_seconds":60,"deny_cooldown_seconds":1}"#,
    ] {
        fs::write(fixture.file(), invalid).unwrap();
        assert_eq!(failure(), PreferencesError::InvalidPreferences);
    }
    let _locked = OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(fixture.file())
        .unwrap();
    assert!(matches!(
        failure(),
        PreferencesError::ReadFailed | PreferencesError::AccessDenied
    ));
}
