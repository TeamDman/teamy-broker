use super::WINDOW_CLASS_NAME;
use super::disposition;
use super::show_shared;
use crate::broker::work_state::WorkState;
use crate::platform::native_approval::build_credential_spec;
use crate::platform::native_approval::build_preview_spec;
use crate::protocol::AcquireRequest;
use crate::protocol::ApprovalPreviewDisposition;
use crate::protocol::ApprovalPreviewEventKind;
use crate::protocol::Backend;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;
use std::thread;
use std::time::Duration;

#[test]
fn cancelled_or_expired_test_cannot_report_approval() {
    assert_eq!(
        disposition(true, false, 0, 100),
        ApprovalPreviewDisposition::Cancelled
    );
    assert_eq!(
        disposition(false, true, 0, 100),
        ApprovalPreviewDisposition::TimedOut
    );
    assert_eq!(
        disposition(true, true, 0, 100),
        ApprovalPreviewDisposition::Cancelled
    );
}

#[test]
fn close_and_native_failure_are_distinct_from_test_deny() {
    assert_eq!(
        disposition(false, false, 0, 100),
        ApprovalPreviewDisposition::ApprovedTest
    );
    assert_eq!(
        disposition(false, false, 0, 101),
        ApprovalPreviewDisposition::DeniedTest
    );
    assert_eq!(
        disposition(false, false, 0, 2),
        ApprovalPreviewDisposition::Closed
    );
    assert_eq!(
        disposition(false, false, -1, 100),
        ApprovalPreviewDisposition::Unavailable
    );
}

#[test]
fn custom_window_opens_paints_captures_metadata_and_cancels_cleanly() {
    let spec = build_preview_spec(4242);
    let cancel = Arc::new(AtomicBool::new(false));
    let cancel_trigger = Arc::clone(&cancel);
    let activity = Arc::new(WorkState::default());
    let work = activity.request().unwrap();
    let stopper = thread::spawn(move || {
        thread::sleep(Duration::from_millis(250));
        cancel_trigger.store(true, Ordering::SeqCst);
    });
    let result = show_shared(&spec, 4242, &cancel, Some(work), true, None).unwrap();
    stopper.join().unwrap();

    assert_eq!(result.disposition, ApprovalPreviewDisposition::Cancelled);
    assert_eq!(result.task_dialog_hresult, 0);
    assert_eq!(result.connected_client_pid, 4242);
    assert!(
        result
            .events
            .iter()
            .any(|event| event.kind == ApprovalPreviewEventKind::Created
                && event.class == WINDOW_CLASS_NAME),
        "expected Created event with custom window class, got: {:?}",
        result.events
    );
    assert!(
        result
            .events
            .iter()
            .any(|event| event.kind == ApprovalPreviewEventKind::Destroyed),
        "expected Destroyed event, got: {:?}",
        result.events
    );
    assert_eq!(activity.snapshot().counts, [0; 6]);
}

#[test]
fn credential_and_fixture_specs_build_structured_rows_without_truncating() {
    let request = AcquireRequest {
        account: "synthetic-account".into(),
        secret_ref: "op://Synthetic/Service/credential".into(),
        purpose: "Run automated integration test".into(),
        requesting_app: "synthetic-app".into(),
        destination: "https://api.example.invalid/v1".into(),
        backend: Backend::Memory,
    };
    let live = build_credential_spec(&request, 9001, false, false, false);
    assert_eq!(live.rows.len(), 6);
    assert!(!live.show_supply_section);
    assert!(live.mode_notice.is_none());
    assert!(live.initial_banner.is_none());
    assert!(
        live.rows
            .iter()
            .any(|row| row.value == request.secret_ref && row.monospace)
    );

    let fixture = build_credential_spec(&request, 9001, true, true, true);
    assert_eq!(fixture.rows.len(), 6);
    assert!(fixture.show_supply_section);
    assert!(fixture.mode_notice.is_some());
    assert!(fixture.initial_banner.is_none());
}
