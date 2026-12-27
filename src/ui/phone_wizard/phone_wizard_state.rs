use super::PhoneWizardAction;
use super::PhoneWizardReport;
use super::PhoneWizardSnapshot;
use super::PhoneWizardStep;
use crate::broker::phone::config::PhoneConnectionString;
use crate::protocol::pairing_comparison::PairingCode;
use crate::protocol::phone_status::PhoneConnectionState;
use crossterm::event::KeyCode;
use crossterm::event::KeyEvent;
use crossterm::event::KeyEventKind;
use crossterm::event::KeyModifiers;
use std::fmt;
use std::time::Duration;
use std::time::Instant;
use zeroize::Zeroize;
use zeroize::Zeroizing;

const CONFIGURE_HINT: &str = "teamy-broker phone configure --desktop-ip <DESKTOP_IP> --phone-ip <PHONE_IP> --desktop-node <DESKTOP_NODE> --phone-node <PHONE_NODE> --tailnet-user <USER_ID> --phone-name <PHONE_DNS> --java-executable <JAVA_EXE>";

/// Pure interactive state machine for `teamy-broker phone wizard`.
pub struct PhoneWizardState {
    pub snapshot: PhoneWizardSnapshot,
    pub armed_until: Option<Instant>,
    pub confirm_revoke: bool,
    pub comparison_input_mode: bool,
    comparison_input: Zeroizing<String>,
    pub notice: Option<String>,
    pub notice_is_error: bool,
    pub busy_label: Option<String>,
    pub dropped_log_records: u64,
}

impl Default for PhoneWizardState {
    fn default() -> Self {
        Self::new(PhoneWizardSnapshot::default())
    }
}

impl fmt::Debug for PhoneWizardState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PhoneWizardState")
            .field("snapshot", &self.snapshot)
            .field("armed_until", &self.armed_until)
            .field("confirm_revoke", &self.confirm_revoke)
            .field("comparison_input_mode", &self.comparison_input_mode)
            .field("comparison_input", &"[redacted]")
            .field("notice", &self.notice)
            .field("notice_is_error", &self.notice_is_error)
            .field("busy_label", &self.busy_label)
            .field("dropped_log_records", &self.dropped_log_records)
            .finish()
    }
}

impl Drop for PhoneWizardState {
    fn drop(&mut self) {
        self.comparison_input.zeroize();
    }
}

impl PhoneWizardState {
    #[must_use]
    pub fn new(snapshot: PhoneWizardSnapshot) -> Self {
        Self {
            snapshot,
            armed_until: None,
            confirm_revoke: false,
            comparison_input_mode: false,
            comparison_input: Zeroizing::new(String::new()),
            notice: None,
            notice_is_error: false,
            busy_label: None,
            dropped_log_records: 0,
        }
    }

    /// Derive the active wizard stage from the current broker and profile snapshot.
    #[must_use]
    pub fn step(&self) -> PhoneWizardStep {
        if !self.snapshot.broker_running {
            return PhoneWizardStep::BrokerStopped;
        }
        if let Some(status) = &self.snapshot.phone_status {
            if status.paired {
                return if self
                    .snapshot
                    .cosigner_info
                    .as_ref()
                    .is_some_and(|info| info.registered && info.spki_b64.is_some())
                {
                    PhoneWizardStep::PairedReady
                } else {
                    PhoneWizardStep::PairedWaitingCosigner
                };
            }
            if status.pairing_window_open {
                return if self.snapshot.pairing_inspection.is_some() {
                    PhoneWizardStep::ComparisonActive
                } else {
                    PhoneWizardStep::PairingArmed
                };
            }
        }
        if !self.snapshot.profile_configured {
            return PhoneWizardStep::ProfileMissing;
        }
        PhoneWizardStep::UnpairedIdle
    }

    pub fn apply_snapshot(&mut self, snapshot: PhoneWizardSnapshot) {
        let still_pairing = snapshot
            .phone_status
            .as_ref()
            .is_some_and(|status| status.pairing_window_open);
        let still_paired = snapshot
            .phone_status
            .as_ref()
            .is_some_and(|status| status.paired);
        let has_comparison = snapshot.pairing_inspection.is_some();

        if !still_pairing {
            self.armed_until = None;
        }
        if !has_comparison {
            self.exit_comparison_input();
        }
        if !still_paired {
            self.confirm_revoke = false;
        }
        self.snapshot = snapshot;
    }

    pub fn mark_armed_now(&mut self, now: Instant) {
        self.armed_until = Some(now + Duration::from_mins(5));
        self.confirm_revoke = false;
        self.exit_comparison_input();
    }

    pub fn set_notice(&mut self, message: impl Into<String>, is_error: bool) {
        self.notice = Some(message.into());
        self.notice_is_error = is_error;
    }

    #[must_use]
    pub fn comparison_input_display(&self) -> &str {
        self.comparison_input.as_str()
    }

    #[must_use]
    pub fn connection_uri_string(&self) -> Option<String> {
        self.snapshot
            .connection_string
            .as_ref()
            .map(PhoneConnectionString::to_uri_string)
    }

    #[must_use]
    pub fn upgrade_command(&self) -> Option<String> {
        let info = self.snapshot.cosigner_info.as_ref()?;
        if !info.registered {
            return None;
        }
        let spki = info.spki_b64.as_deref()?;
        Some(format!(
            "teamy-mft service upgrade --pin-phone-cosigner-spki {spki}"
        ))
    }

    /// Remaining pairing window time in whole seconds, derived from the authoritative broker
    /// inspection deadline when available or from the local arming timestamp.
    #[must_use]
    pub fn remaining_pairing_seconds(&self, now: Instant, now_unix_ms: u64) -> Option<u64> {
        if let Some(inspection) = &self.snapshot.pairing_inspection {
            let remaining_ms = inspection.expires_unix_ms.saturating_sub(now_unix_ms);
            return Some(remaining_ms.saturating_add(999) / 1000);
        }
        self.armed_until
            .map(|until| until.saturating_duration_since(now).as_secs())
    }

    /// Format a 64-character lowercase/uppercase SHA-256 hex fingerprint into readable 4-char groups.
    #[must_use]
    pub fn format_spki_fingerprint(hex: &str) -> String {
        let upper = hex.to_ascii_uppercase();
        let mut out = String::with_capacity(upper.len() + upper.len() / 4);
        for (index, ch) in upper.chars().enumerate() {
            if index > 0 && index % 4 == 0 {
                out.push(if index % 32 == 0 { '\n' } else { ' ' });
            }
            out.push(ch);
        }
        out
    }

    /// Process a keyboard press and return any side-effect action to execute.
    pub fn handle_key(&mut self, key: KeyEvent) -> Option<PhoneWizardAction> {
        if key.kind != KeyEventKind::Press {
            return None;
        }
        if key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL) {
            self.exit_comparison_input();
            return Some(PhoneWizardAction::Cancel);
        }
        if self.busy_label.is_some() {
            if matches!(key.code, KeyCode::Char('q') | KeyCode::Esc) {
                return Some(PhoneWizardAction::Quit);
            }
            return None;
        }
        if self.confirm_revoke {
            return self.handle_revoke_confirmation_key(key.code);
        }
        if self.comparison_input_mode {
            return self.handle_comparison_input_key(key.code);
        }

        match key.code {
            KeyCode::Char('q' | 'Q') | KeyCode::Esc => Some(PhoneWizardAction::Quit),
            KeyCode::Char('s' | 'S') if self.step() == PhoneWizardStep::BrokerStopped => {
                Some(PhoneWizardAction::StartBroker)
            }
            KeyCode::Char('c' | 'C') if self.snapshot.connection_string.is_some() => {
                Some(PhoneWizardAction::CopyConnectionString)
            }
            KeyCode::Char('p' | 'P') if self.step() == PhoneWizardStep::UnpairedIdle => {
                self.handle_arm_pairing_key()
            }
            KeyCode::Char('t' | 'T') if self.step() == PhoneWizardStep::ComparisonActive => {
                self.comparison_input.zeroize();
                self.comparison_input_mode = true;
                self.set_notice(
                    "Type the 4-group code shown on your phone (never auto-filled), then press Enter.",
                    false,
                );
                None
            }
            KeyCode::Char('x' | 'X')
                if matches!(
                    self.step(),
                    PhoneWizardStep::PairingArmed | PhoneWizardStep::ComparisonActive
                ) =>
            {
                let attempt_id = self
                    .snapshot
                    .phone_status
                    .as_ref()
                    .and_then(|status| status.pairing_attempt_id.clone())
                    .or_else(|| {
                        self.snapshot
                            .pairing_inspection
                            .as_ref()
                            .map(|inspect| inspect.attempt_id.clone())
                    });
                attempt_id.map(|attempt_id| PhoneWizardAction::CancelPairing { attempt_id })
            }
            KeyCode::Char('r' | 'R')
                if matches!(
                    self.step(),
                    PhoneWizardStep::PairedWaitingCosigner | PhoneWizardStep::PairedReady
                ) =>
            {
                self.confirm_revoke = true;
                self.set_notice(
                    "Press [y] to revoke paired phone and clear its co-signer key, or [n]/[Esc] to cancel.",
                    true,
                );
                None
            }
            KeyCode::Char('e' | 'E') if self.upgrade_command().is_some() => {
                Some(PhoneWizardAction::CopyUpgradeCommand)
            }
            KeyCode::Char('g' | 'G') => Some(PhoneWizardAction::Refresh),
            _ => None,
        }
    }

    fn handle_arm_pairing_key(&mut self) -> Option<PhoneWizardAction> {
        if !self.snapshot.pairing_runtime_available {
            self.set_notice(
                "Pairing runtime files are missing beside teamy-broker.exe; run .\\install.ps1 or .\\package-broker.ps1 and restart the broker.",
                true,
            );
            return None;
        }
        if !self.snapshot.java_available {
            self.set_notice(
                "Configured Java executable is unavailable; fix phone profile before pairing.",
                true,
            );
            return None;
        }
        Some(PhoneWizardAction::ArmPairing)
    }

    fn handle_revoke_confirmation_key(&mut self, code: KeyCode) -> Option<PhoneWizardAction> {
        match code {
            KeyCode::Char('y' | 'Y') => {
                self.confirm_revoke = false;
                Some(PhoneWizardAction::RevokePhone)
            }
            KeyCode::Char('n' | 'N') | KeyCode::Esc => {
                self.confirm_revoke = false;
                self.set_notice("Revocation cancelled.", false);
                None
            }
            KeyCode::Char('q' | 'Q') => {
                self.confirm_revoke = false;
                Some(PhoneWizardAction::Quit)
            }
            _ => None,
        }
    }

    fn handle_comparison_input_key(&mut self, code: KeyCode) -> Option<PhoneWizardAction> {
        match code {
            KeyCode::Esc => {
                self.exit_comparison_input();
                self.set_notice("Comparison entry cancelled.", false);
                None
            }
            KeyCode::Backspace => {
                self.pop_comparison_hex();
                None
            }
            KeyCode::Char(' ') => None,
            KeyCode::Char(ch) if ch.is_ascii_hexdigit() => {
                self.push_comparison_hex(ch);
                None
            }
            KeyCode::Enter => {
                let hex_count = self
                    .comparison_input
                    .bytes()
                    .filter(u8::is_ascii_hexdigit)
                    .count();
                if hex_count != 16 {
                    self.set_notice(
                        "Enter all 16 hex characters (4 groups of 4) from your phone before pressing Enter.",
                        true,
                    );
                    return None;
                }
                let Some(attempt_id) = self
                    .snapshot
                    .pairing_inspection
                    .as_ref()
                    .map(|inspect| inspect.attempt_id.clone())
                else {
                    self.exit_comparison_input();
                    self.set_notice("Pairing comparison is no longer active.", true);
                    return None;
                };
                let comparison = self.comparison_input.as_str().to_owned();
                self.exit_comparison_input();
                Some(PhoneWizardAction::ConfirmComparison {
                    attempt_id,
                    code: PairingCode { comparison },
                })
            }
            _ => None,
        }
    }

    fn push_comparison_hex(&mut self, ch: char) {
        let hex_count = self
            .comparison_input
            .bytes()
            .filter(u8::is_ascii_hexdigit)
            .count();
        if hex_count >= 16 {
            return;
        }
        if hex_count > 0 && hex_count % 4 == 0 {
            self.comparison_input.push(' ');
        }
        self.comparison_input.push(ch.to_ascii_uppercase());
    }

    fn pop_comparison_hex(&mut self) {
        while let Some(last) = self.comparison_input.pop() {
            if last.is_ascii_hexdigit() {
                break;
            }
        }
        if self.comparison_input.ends_with(' ') {
            self.comparison_input.pop();
        }
    }

    fn exit_comparison_input(&mut self) {
        self.comparison_input.zeroize();
        self.comparison_input_mode = false;
    }

    /// Build a structured non-interactive status report for `--no-ui`, redirected `stderr`, or JSON stdout.
    #[must_use]
    pub fn to_report(&self) -> PhoneWizardReport {
        let step = self.step();
        let paired = self
            .snapshot
            .phone_status
            .as_ref()
            .is_some_and(|status| status.paired);
        let pairing_window_open = self
            .snapshot
            .phone_status
            .as_ref()
            .is_some_and(|status| status.pairing_window_open);
        let pairing_attempt_id = self
            .snapshot
            .phone_status
            .as_ref()
            .and_then(|status| status.pairing_attempt_id.clone());
        let connection = self.snapshot.phone_status.as_ref().map(|status| {
            match status.connection {
                PhoneConnectionState::Connected => "Connected",
                PhoneConnectionState::Disconnected => "Disconnected",
            }
            .to_owned()
        });
        let cosigner_registered = self
            .snapshot
            .cosigner_info
            .as_ref()
            .is_some_and(|info| info.registered);
        let cosigner_spki_sha256 = self
            .snapshot
            .cosigner_info
            .as_ref()
            .and_then(|info| info.spki_sha256.clone());

        let mut next_steps = match step {
            PhoneWizardStep::BrokerStopped => vec![
                "Start the broker daemon: `teamy-broker start` (or run `teamy-broker setup` first if this user is not set up yet).".to_owned(),
                "Re-run `teamy-broker phone wizard` in an interactive terminal.".to_owned(),
            ],
            PhoneWizardStep::ProfileMissing => vec![
                "Stop the broker if changing config, then configure Tailscale peer scope:".to_owned(),
                CONFIGURE_HINT.to_owned(),
                "Verify readiness with `teamy-broker phone config validate`, then run `teamy-broker start`.".to_owned(),
            ],
            PhoneWizardStep::UnpairedIdle => vec![
                "Copy the connection string into the Android app (Step 1: Paste & Apply).".to_owned(),
                "Arm the 5-minute enrollment window with `teamy-broker phone pair` (or interactive `teamy-broker phone wizard`).".to_owned(),
                "Tap Pair Phone on Android and confirm the 4-group code on both screens.".to_owned(),
            ],
            PhoneWizardStep::PairingArmed => vec![
                "Paste the connection string into the Android app if not already saved.".to_owned(),
                "Tap Pair Phone on Android before the 5-minute window expires.".to_owned(),
                "Confirm the 4-group code on both screens (or run `teamy-broker phone inspect` / `phone confirm`).".to_owned(),
            ],
            PhoneWizardStep::ComparisonActive => vec![
                "Verify all 4 groups match on your phone and tap Codes Match on Android.".to_owned(),
                "Confirm on desktop via the native dialog or `teamy-broker phone confirm --attempt-id <ID> --comparison-stdin`.".to_owned(),
            ],
            PhoneWizardStep::PairedWaitingCosigner => vec![
                "Open the Teamy Broker Android app and tap Start Approval Connection.".to_owned(),
                "Wait for the phone to register its Android Keystore ECDSA P-256 co-signer key, then verify with `teamy-broker phone cosigner export`.".to_owned(),
            ],
            PhoneWizardStep::PairedReady => vec![
                "Compare the SHA-256 fingerprint against Step 3 in the Android app.".to_owned(),
                "Run elevated `teamy-mft service upgrade --pin-phone-cosigner-spki <SPKI>` to pin the hardware co-signer.".to_owned(),
            ],
        };
        if !self.snapshot.pairing_runtime_available
            && matches!(
                step,
                PhoneWizardStep::BrokerStopped
                    | PhoneWizardStep::ProfileMissing
                    | PhoneWizardStep::UnpairedIdle
            )
        {
            next_steps.insert(
                0,
                "Install teamy-broker.exe together with its verified pairing/ runtime via `.\\install.ps1` (or `.\\package-broker.ps1`), then restart the broker.".to_owned(),
            );
        }

        PhoneWizardReport {
            step: step.slug().to_owned(),
            broker_running: self.snapshot.broker_running,
            profile_configured: self.snapshot.profile_configured,
            java_available: self.snapshot.java_available,
            pairing_runtime_available: self.snapshot.pairing_runtime_available,
            paired,
            pairing_window_open,
            pairing_attempt_id,
            connection,
            cosigner_registered,
            cosigner_spki_sha256,
            connection_string: self.connection_uri_string(),
            upgrade_command: self.upgrade_command(),
            next_steps,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::PhoneStatus;
    use crate::protocol::pairing_comparison::PairingInspection;
    use crate::protocol::phone_status::PhoneDiagnostic;
    use crate::protocol::phone_status::PhoneRuntimeState;

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    #[test]
    fn comparison_input_formats_groups_and_never_autofills_desktop_code() {
        let mut state = PhoneWizardState::new(PhoneWizardSnapshot {
            broker_running: true,
            profile_configured: true,
            java_available: true,
            pairing_runtime_available: true,
            phone_status: Some(PhoneStatus {
                paired: false,
                pairing_window_open: true,
                pairing_attempt_id: Some("00000000-0000-4000-8000-000000000001".into()),
                listener: true,
                connection: PhoneConnectionState::Disconnected,
                runtime: PhoneRuntimeState::Running,
                diagnostic: PhoneDiagnostic::default(),
                scope: "persistent-no-vault-preview-v1".into(),
                peer: "redacted".into(),
                pairing_runtime_available: Some(true),
            }),
            pairing_inspection: Some(PairingInspection {
                attempt_id: "00000000-0000-4000-8000-000000000001".into(),
                expires_unix_ms: 9_999_999_999_999,
                comparison: "ABCD 1234 DCBA 5678".into(),
                remaining_wrong_attempts: 3,
            }),
            ..PhoneWizardSnapshot::default()
        });

        assert_eq!(state.step(), PhoneWizardStep::ComparisonActive);
        // Entering input mode starts strictly empty (never copied from desktop's own code).
        assert!(state.handle_key(key(KeyCode::Char('t'))).is_none());
        assert!(state.comparison_input_mode);
        assert_eq!(state.comparison_input_display(), "");

        // Hex 'c' while typing must type 'C', NOT trigger CopyConnectionString!
        for ch in "abcd1234dcba5678".chars() {
            assert!(state.handle_key(key(KeyCode::Char(ch))).is_none());
        }
        assert_eq!(state.comparison_input_display(), "ABCD 1234 DCBA 5678");
        assert!(!format!("{state:?}").contains("ABCD"));

        let action = state.handle_key(key(KeyCode::Enter)).unwrap();
        let PhoneWizardAction::ConfirmComparison { attempt_id, code } = action else {
            panic!("expected ConfirmComparison");
        };
        assert_eq!(attempt_id, "00000000-0000-4000-8000-000000000001");
        assert_eq!(code.comparison, "ABCD 1234 DCBA 5678");
        assert!(!state.comparison_input_mode);
        assert_eq!(state.comparison_input_display(), "");
    }

    #[test]
    fn revoke_requires_explicit_confirmation() {
        let mut state = PhoneWizardState::new(PhoneWizardSnapshot {
            broker_running: true,
            profile_configured: true,
            java_available: true,
            pairing_runtime_available: true,
            phone_status: Some(PhoneStatus {
                paired: true,
                pairing_window_open: false,
                pairing_attempt_id: None,
                listener: true,
                connection: PhoneConnectionState::Connected,
                runtime: PhoneRuntimeState::Running,
                diagnostic: PhoneDiagnostic::default(),
                scope: "persistent-no-vault-preview-v1".into(),
                peer: "redacted".into(),
                pairing_runtime_available: Some(true),
            }),
            ..PhoneWizardSnapshot::default()
        });

        assert!(state.handle_key(key(KeyCode::Char('r'))).is_none());
        assert!(state.confirm_revoke);
        assert!(state.handle_key(key(KeyCode::Char('n'))).is_none());
        assert!(!state.confirm_revoke);

        assert!(state.handle_key(key(KeyCode::Char('r'))).is_none());
        assert!(matches!(
            state.handle_key(key(KeyCode::Char('y'))),
            Some(PhoneWizardAction::RevokePhone)
        ));
    }

    #[test]
    fn spki_fingerprint_formats_into_two_grouped_lines() {
        let formatted = PhoneWizardState::format_spki_fingerprint(&"a1b2".repeat(16));
        assert_eq!(formatted.lines().count(), 2);
        assert!(formatted.starts_with("A1B2 A1B2 A1B2 A1B2"));
    }

    #[test]
    fn missing_pairing_runtime_blocks_arming_and_guides_installation() {
        let mut state = PhoneWizardState::new(PhoneWizardSnapshot {
            broker_running: true,
            profile_configured: true,
            java_available: true,
            pairing_runtime_available: false,
            ..PhoneWizardSnapshot::default()
        });
        assert_eq!(state.step(), PhoneWizardStep::UnpairedIdle);
        assert!(state.handle_key(key(KeyCode::Char('p'))).is_none());
        assert!(state.notice_is_error);
        let notice = state.notice.as_deref().unwrap();
        assert!(notice.contains("install.ps1"), "{notice}");
        assert!(notice.contains("package-broker.ps1"), "{notice}");

        let report = state.to_report();
        assert!(!report.pairing_runtime_available);
        assert!(report.next_steps.first().is_some_and(
            |step| step.contains("install.ps1") && step.contains("package-broker.ps1")
        ));
    }
}
