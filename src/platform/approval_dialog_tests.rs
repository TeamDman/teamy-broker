use super::APPROVE;
use super::DENY;
use super::VK_RETURN;
use super::VK_RIGHT;
use super::VK_SPACE;
use super::VK_TAB;
use super::WINDOW_CLASS_NAME;
use super::WM_KEYDOWN;
use super::disposition;
use super::identity;
use super::show_shared;
use crate::broker::grants::ApprovalDuration;
use crate::broker::preferences::ApprovalCooldownSeconds;
use crate::broker::preferences::ApprovalCooldowns;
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
use std::time::Instant;
use windows_sys::Win32::UI::WindowsAndMessaging::FindWindowW;
use windows_sys::Win32::UI::WindowsAndMessaging::IsWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::IsWindowVisible;
use windows_sys::Win32::UI::WindowsAndMessaging::PostMessageW;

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
    let outcome = show_shared(&spec, 4242, &cancel, Some(work), true, None, None).unwrap();
    let result = outcome.preview;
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

#[test]
fn enter_is_blocked_until_deny_arms() {
    check_enter(ApprovalCooldowns::default());
}

#[test]
fn enter_denies_immediately_with_zero_cooldowns() {
    let zero = ApprovalCooldownSeconds::try_from(0).unwrap();
    check_enter(ApprovalCooldowns {
        approve: zero,
        deny: zero,
    });
}

fn check_enter(cooldowns: ApprovalCooldowns) {
    let mut spec = build_preview_spec(4242).with_cooldowns(cooldowns);
    spec.window_title = format!("Cooldown test {}", uuid::Uuid::new_v4());
    let title = identity::wide(&spec.window_title);
    let cancel = Arc::new(AtomicBool::new(false));
    let trigger = Arc::clone(&cancel);
    let driver = thread::spawn(move || {
        let class = identity::wide(WINDOW_CLASS_NAME);
        let deadline = Instant::now() + Duration::from_secs(5);
        let success = 'drive: {
            let hwnd = loop {
                if Instant::now() >= deadline {
                    break 'drive false;
                }
                // SAFETY: both UTF-16 strings are terminated and live through the call.
                let hwnd = unsafe { FindWindowW(class.as_ptr(), title.as_ptr()) };
                // SAFETY: visibility is queried only for the matching test window.
                if !hwnd.is_null() && unsafe { IsWindowVisible(hwnd) } != 0 {
                    break hwnd;
                }
                thread::sleep(Duration::from_millis(10));
            };
            // SAFETY: the key message carries only scalar values, with no borrowed pointers.
            let enter =
                || unsafe { PostMessageW(hwnd, WM_KEYDOWN, usize::from(VK_RETURN), 1) != 0 };
            // SAFETY: IsWindow accepts a potentially destroyed window handle.
            let open = || unsafe { IsWindow(hwnd) != 0 };
            let visible = Instant::now();
            if cooldowns.deny_seconds() != 0 {
                thread::sleep(Duration::from_millis(200));
                if !enter() {
                    break 'drive false;
                }
                thread::sleep(Duration::from_millis(250));
                if !open() {
                    break 'drive false;
                }
                thread::sleep(Duration::from_millis(700));
            }
            if !enter() {
                break 'drive false;
            }
            while open() {
                if Instant::now() >= deadline {
                    break 'drive false;
                }
                thread::sleep(Duration::from_millis(10));
            }
            cooldowns.deny_seconds() != 0 || visible.elapsed() < Duration::from_secs(1)
        };
        if !success {
            trigger.store(true, Ordering::SeqCst);
        }
        success
    });
    let outcome = show_shared(&spec, 4242, &cancel, None, true, None, None).unwrap();
    let result = outcome.preview;
    assert!(
        driver.join().unwrap(),
        "Window did not follow the expected cooldown timing"
    );
    assert_eq!(result.disposition, ApprovalPreviewDisposition::DeniedTest);
    assert_eq!(result.selected_button, DENY);
    assert_eq!(result.task_dialog_hresult, 0);
}

#[test]
fn credential_dialog_keyboard_selects_duration_blocks_enter_on_selector_and_returns_duration() {
    let request = AcquireRequest {
        account: "synthetic-account".into(),
        secret_ref: "op://Synthetic/Service/credential".into(),
        purpose: "verify keyboard duration selection".into(),
        requesting_app: "synthetic-app".into(),
        destination: "https://api.example.invalid".into(),
        backend: Backend::Memory,
    };
    let zero = ApprovalCooldownSeconds::try_from(0).unwrap();
    let mut spec = build_credential_spec(&request, 4242, false, false, false).with_cooldowns(
        ApprovalCooldowns {
            approve: zero,
            deny: zero,
        },
    );
    spec.window_title = format!("Duration test {}", uuid::Uuid::new_v4());
    let title = identity::wide(&spec.window_title);
    let cancel = Arc::new(AtomicBool::new(false));
    let trigger = Arc::clone(&cancel);
    let driver = thread::spawn(move || {
        let class = identity::wide(WINDOW_CLASS_NAME);
        let deadline = Instant::now() + Duration::from_secs(5);
        let success = 'drive: {
            let hwnd = loop {
                if Instant::now() >= deadline {
                    break 'drive false;
                }
                // SAFETY: both UTF-16 strings are NUL-terminated and live through the call.
                let hwnd = unsafe { FindWindowW(class.as_ptr(), title.as_ptr()) };
                // SAFETY: visibility is queried only for the matching test window.
                if !hwnd.is_null() && unsafe { IsWindowVisible(hwnd) } != 0 {
                    break hwnd;
                }
                thread::sleep(Duration::from_millis(10));
            };
            // SAFETY: key messages carry scalar virtual keys with no borrowed pointers.
            let send_key =
                |vk: u16| unsafe { PostMessageW(hwnd, WM_KEYDOWN, usize::from(vk), 1) != 0 };
            // SAFETY: IsWindow accepts a potentially destroyed window handle.
            let open = || unsafe { IsWindow(hwnd) != 0 };

            // Tab from initial Deny focus -> +30s timeout extension; Space/Enter there adds time
            // without ever approving or closing the window.
            if !send_key(VK_TAB) || !send_key(VK_SPACE) || !send_key(VK_RETURN) {
                break 'drive false;
            }
            thread::sleep(Duration::from_millis(80));
            if !open() {
                break 'drive false;
            }
            // Tab to Account Show/Hide toggle; Space/Enter toggles visibility without closing.
            if !send_key(VK_TAB) || !send_key(VK_SPACE) || !send_key(VK_RETURN) {
                break 'drive false;
            }
            thread::sleep(Duration::from_millis(80));
            if !open() {
                break 'drive false;
            }
            // Tab to DurationSelector, step Right twice -> 4h.
            if !send_key(VK_TAB) || !send_key(VK_RIGHT) || !send_key(VK_RIGHT) {
                break 'drive false;
            }
            // Pressing Enter on DurationSelector must NEVER approve or close the window.
            if !send_key(VK_RETURN) {
                break 'drive false;
            }
            thread::sleep(Duration::from_millis(120));
            if !open() {
                break 'drive false;
            }
            // Tab to Approve button and confirm with Enter.
            if !send_key(VK_TAB) || !send_key(VK_RETURN) {
                break 'drive false;
            }
            while open() {
                if Instant::now() >= deadline {
                    break 'drive false;
                }
                thread::sleep(Duration::from_millis(10));
            }
            true
        };
        if !success {
            trigger.store(true, Ordering::SeqCst);
        }
        success
    });
    let outcome = show_shared(&spec, 4242, &cancel, None, true, None, None).unwrap();
    assert!(
        driver.join().unwrap(),
        "Window did not follow expected duration keyboard flow"
    );
    assert_eq!(
        outcome.preview.disposition,
        ApprovalPreviewDisposition::ApprovedTest
    );
    assert_eq!(outcome.preview.selected_button, APPROVE);
    assert_eq!(outcome.duration, ApprovalDuration::FourHours);
}
