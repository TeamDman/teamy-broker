use super::PhoneWizardState;
use super::PhoneWizardStep;
use crate::protocol::phone_status::PhoneConnectionState;
use ratatui::Frame;
use ratatui::layout::Alignment;
use ratatui::layout::Constraint;
use ratatui::layout::Direction;
use ratatui::layout::Layout;
use ratatui::layout::Rect;
use ratatui::style::Color;
use ratatui::style::Modifier;
use ratatui::style::Style;
use ratatui::text::Line;
use ratatui::text::Span;
use ratatui::widgets::Block;
use ratatui::widgets::BorderType;
use ratatui::widgets::Borders;
use ratatui::widgets::Paragraph;
use ratatui::widgets::Wrap;
use std::time::Instant;

/// Stateless Ratatui renderer for [`PhoneWizardState`].
#[derive(Debug, Clone, Copy, Default)]
pub struct PhoneWizardView;

impl PhoneWizardView {
    /// Render the inline wizard panel into `frame`, adapting cleanly to tiny terminal heights.
    pub fn render(frame: &mut Frame<'_>, state: &PhoneWizardState, now: Instant, now_unix_ms: u64) {
        let area = frame.area();
        if area.height == 0 || area.width == 0 {
            return;
        }
        if area.height < 6 {
            render_compact(frame, area, state, now, now_unix_ms);
            return;
        }

        let step = state.step();
        let border_color = match step {
            PhoneWizardStep::BrokerStopped | PhoneWizardStep::ProfileMissing => Color::Yellow,
            PhoneWizardStep::ComparisonActive => Color::Cyan,
            PhoneWizardStep::PairedReady => Color::Green,
            PhoneWizardStep::UnpairedIdle
            | PhoneWizardStep::PairingArmed
            | PhoneWizardStep::PairedWaitingCosigner => Color::Blue,
        };

        let title = format!(" Teamy Broker · Phone Wizard — {} ", step.label());
        let outer = Block::default()
            .title(Span::styled(
                title,
                Style::default()
                    .fg(border_color)
                    .add_modifier(Modifier::BOLD),
            ))
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(border_color));
        let inner = outer.inner(area);
        frame.render_widget(outer, area);

        if inner.height < 3 || inner.width < 10 {
            render_compact(frame, inner, state, now, now_unix_ms);
            return;
        }

        let notice_height = u16::from(state.notice.is_some() || state.busy_label.is_some());
        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(1),
                Constraint::Min(2),
                Constraint::Length(notice_height),
                Constraint::Length(1),
            ])
            .split(inner);

        render_status_bar(frame, chunks[0], state);
        render_step_body(frame, chunks[1], state, now, now_unix_ms);
        if notice_height > 0 {
            render_notice(frame, chunks[2], state);
        }
        render_key_hints(frame, chunks[3], state);
    }
}

fn render_compact(
    frame: &mut Frame<'_>,
    area: Rect,
    state: &PhoneWizardState,
    now: Instant,
    now_unix_ms: u64,
) {
    let step = state.step();
    let mut lines = vec![Line::from(vec![
        Span::styled(
            "Phone Wizard: ",
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw(step.label()),
    ])];
    if area.height >= 2 {
        let summary = match step {
            PhoneWizardStep::BrokerStopped => "Broker stopped · press [s] to start, [q] quit",
            PhoneWizardStep::ProfileMissing => "Profile missing · run phone configure · [q] quit",
            PhoneWizardStep::UnpairedIdle => "Ready · [p] arm pairing · [c] copy URI · [q] quit",
            PhoneWizardStep::PairingArmed => {
                "Pairing window open · [c] copy URI · [x] cancel · [q] quit"
            }
            PhoneWizardStep::ComparisonActive => {
                "Verify 4-group code · [t] enter code · [x] cancel · [q] quit"
            }
            PhoneWizardStep::PairedWaitingCosigner => {
                "Paired · waiting for phone co-signer · [r] revoke · [q] quit"
            }
            PhoneWizardStep::PairedReady => {
                "Paired & co-signer ready · [e] copy upgrade cmd · [r] revoke · [q] quit"
            }
        };
        lines.push(Line::from(summary));
    }
    if area.height >= 3
        && let Some(inspection) = &state.snapshot.pairing_inspection
    {
        let remaining = state
            .remaining_pairing_seconds(now, now_unix_ms)
            .unwrap_or(0);
        lines.push(Line::from(format!(
            "Code: {} ({remaining}s left)",
            inspection.comparison
        )));
    }
    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: true }), area);
}

fn render_status_bar(frame: &mut Frame<'_>, area: Rect, state: &PhoneWizardState) {
    let broker_span = if state.snapshot.broker_running {
        Span::styled(
            " Broker: Running ",
            Style::default()
                .fg(Color::Black)
                .bg(Color::Green)
                .add_modifier(Modifier::BOLD),
        )
    } else {
        Span::styled(
            " Broker: Stopped ",
            Style::default()
                .fg(Color::Black)
                .bg(Color::Yellow)
                .add_modifier(Modifier::BOLD),
        )
    };

    let profile_span = if state.snapshot.profile_configured && state.snapshot.java_available {
        Span::styled(
            " Profile: Ready ",
            Style::default().fg(Color::Black).bg(Color::Green),
        )
    } else if state.snapshot.profile_configured {
        Span::styled(
            " Profile: Java Missing ",
            Style::default().fg(Color::Black).bg(Color::Yellow),
        )
    } else {
        Span::styled(
            " Profile: Missing ",
            Style::default().fg(Color::Black).bg(Color::Yellow),
        )
    };

    let phone_span = match &state.snapshot.phone_status {
        Some(status) if status.paired && status.connection == PhoneConnectionState::Connected => {
            Span::styled(
                " Phone: Paired · Connected ",
                Style::default()
                    .fg(Color::Black)
                    .bg(Color::Green)
                    .add_modifier(Modifier::BOLD),
            )
        }
        Some(status) if status.paired => Span::styled(
            " Phone: Paired · Disconnected ",
            Style::default().fg(Color::Black).bg(Color::Yellow),
        ),
        Some(status) if status.pairing_window_open => Span::styled(
            " Phone: Pairing Open ",
            Style::default().fg(Color::Black).bg(Color::Cyan),
        ),
        _ => Span::styled(
            " Phone: Unpaired ",
            Style::default().fg(Color::White).bg(Color::DarkGray),
        ),
    };

    let runtime_span = if state.snapshot.pairing_runtime_available {
        Span::styled(
            " Runtime: Ready ",
            Style::default().fg(Color::Black).bg(Color::Green),
        )
    } else {
        Span::styled(
            " Runtime: Missing ",
            Style::default()
                .fg(Color::White)
                .bg(Color::Red)
                .add_modifier(Modifier::BOLD),
        )
    };

    let mut spans = vec![
        broker_span,
        Span::raw(" "),
        profile_span,
        Span::raw(" "),
        runtime_span,
        Span::raw(" "),
        phone_span,
    ];
    if state.dropped_log_records > 0 {
        spans.push(Span::raw(" "));
        spans.push(Span::styled(
            format!(" ({} logs evicted) ", state.dropped_log_records),
            Style::default().fg(Color::Yellow),
        ));
    }
    frame.render_widget(Paragraph::new(Line::from(spans)), area);
}

fn render_step_body(
    frame: &mut Frame<'_>,
    area: Rect,
    state: &PhoneWizardState,
    now: Instant,
    now_unix_ms: u64,
) {
    match state.step() {
        PhoneWizardStep::BrokerStopped => render_broker_stopped(frame, area, state),
        PhoneWizardStep::ProfileMissing => render_profile_missing(frame, area, state),
        PhoneWizardStep::UnpairedIdle => render_unpaired_idle(frame, area, state),
        PhoneWizardStep::PairingArmed => render_pairing_armed(frame, area, state, now, now_unix_ms),
        PhoneWizardStep::ComparisonActive => {
            render_comparison_active(frame, area, state, now, now_unix_ms);
        }
        PhoneWizardStep::PairedWaitingCosigner => render_paired_waiting_cosigner(frame, area),
        PhoneWizardStep::PairedReady => render_paired_ready(frame, area, state),
    }
}

fn render_broker_stopped(frame: &mut Frame<'_>, area: Rect, state: &PhoneWizardState) {
    let mut lines = vec![
        Line::raw(""),
        Line::from(Span::styled(
            "The per-user teamy-broker daemon is not running.",
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD),
        )),
        Line::raw("Press [s] to start teamy-broker detached in the system tray right now."),
        Line::raw(
            "If this is your first time on this Windows account, run `teamy-broker setup` first.",
        ),
    ];
    if !state.snapshot.pairing_runtime_available {
        lines.push(Line::from(Span::styled(
            "Warning: Pairing runtime missing beside teamy-broker.exe; run `.\\install.ps1` or `.\\package-broker.ps1`.",
            Style::default().fg(Color::Red).add_modifier(Modifier::BOLD),
        )));
    }
    if let Some(error) = &state.snapshot.broker_error {
        lines.push(Line::from(Span::styled(
            format!("Broker check: {error}"),
            Style::default().fg(Color::Red),
        )));
    }
    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: true }), area);
}

fn render_profile_missing(frame: &mut Frame<'_>, area: Rect, state: &PhoneWizardState) {
    let mut lines = vec![
        Line::raw(""),
        Line::from(Span::styled(
            "No valid phone-profile.json was found in AppHome.",
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD),
        )),
        Line::raw(
            "Stop the broker (`teamy-broker stop`), then configure your Tailscale peer scope:",
        ),
        Line::from(Span::styled(
            "teamy-broker phone configure --desktop-ip <DESKTOP_IP> --phone-ip <PHONE_IP> \\",
            Style::default().fg(Color::Cyan),
        )),
        Line::from(Span::styled(
            "  --desktop-node <DESKTOP_NODE> --phone-node <PHONE_NODE> \\",
            Style::default().fg(Color::Cyan),
        )),
        Line::from(Span::styled(
            "  --tailnet-user <USER_ID> --phone-name <PHONE_DNS> --java-executable <JAVA_EXE>",
            Style::default().fg(Color::Cyan),
        )),
        Line::raw("Once configured, restart the broker and press [g] to refresh."),
    ];
    if !state.snapshot.pairing_runtime_available {
        lines.push(Line::from(Span::styled(
            "Warning: Pairing runtime missing beside teamy-broker.exe; run `.\\install.ps1` or `.\\package-broker.ps1`.",
            Style::default().fg(Color::Red).add_modifier(Modifier::BOLD),
        )));
    }
    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: true }), area);
}

fn render_unpaired_idle(frame: &mut Frame<'_>, area: Rect, state: &PhoneWizardState) {
    let uri = state
        .connection_uri_string()
        .unwrap_or_else(|| "<unavailable>".to_owned());
    let check_span = |ok: bool, label: &'static str| {
        if ok {
            Span::styled(format!("[OK] {label}"), Style::default().fg(Color::Green))
        } else {
            Span::styled(
                format!("[MISSING] {label}"),
                Style::default().fg(Color::Red).add_modifier(Modifier::BOLD),
            )
        }
    };
    let mut lines = vec![
        Line::from(vec![
            Span::styled("Readiness: ", Style::default().add_modifier(Modifier::BOLD)),
            check_span(state.snapshot.profile_configured, "Profile"),
            Span::raw("  "),
            check_span(state.snapshot.java_available, "Java"),
            Span::raw("  "),
            check_span(state.snapshot.pairing_runtime_available, "Pairing runtime"),
        ]),
        Line::from(Span::styled(
            "Pair your Android phone in two quick steps:",
            Style::default().add_modifier(Modifier::BOLD),
        )),
        Line::from(vec![
            Span::styled("  1. ", Style::default().fg(Color::Cyan)),
            Span::raw(
                "Press [c] to copy the one-line setup string and tap Paste & Apply in Android Step 1:",
            ),
        ]),
        Line::from(Span::styled(
            format!("     {uri}"),
            Style::default().fg(Color::Green),
        )),
        Line::from(vec![
            Span::styled("  2. ", Style::default().fg(Color::Cyan)),
            Span::raw(
                "Press [p] to arm a 5-minute pairing window, then tap Pair Phone on Android.",
            ),
        ]),
    ];
    if !state.snapshot.pairing_runtime_available {
        lines.push(Line::from(Span::styled(
            "Warning: Pairing runtime missing beside teamy-broker.exe; run `.\\install.ps1` or `.\\package-broker.ps1` and restart broker.",
            Style::default().fg(Color::Red).add_modifier(Modifier::BOLD),
        )));
    }
    if !state.snapshot.java_available {
        lines.push(Line::from(Span::styled(
            "Warning: Configured Java executable is missing; validate with `teamy-broker phone config validate`.",
            Style::default().fg(Color::Red),
        )));
    }
    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: true }), area);
}

fn render_pairing_armed(
    frame: &mut Frame<'_>,
    area: Rect,
    state: &PhoneWizardState,
    now: Instant,
    now_unix_ms: u64,
) {
    let uri = state
        .connection_uri_string()
        .unwrap_or_else(|| "<configure phone-profile.json>".to_owned());
    let countdown = state
        .remaining_pairing_seconds(now, now_unix_ms)
        .map_or_else(
            || "Active (5-minute window)".to_owned(),
            |secs| format!("{}:{:02} remaining", secs / 60, secs % 60),
        );
    let attempt_id = state
        .snapshot
        .phone_status
        .as_ref()
        .and_then(|status| status.pairing_attempt_id.as_deref())
        .unwrap_or("pending");

    let lines = vec![
        Line::raw(""),
        Line::from(vec![
            Span::styled(
                "Pairing window armed ",
                Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(format!("({countdown})"), Style::default().fg(Color::Yellow)),
            Span::raw(format!(" · Attempt {attempt_id}")),
        ]),
        Line::raw("1. Copy connection string with [c] and tap Paste & Apply on Android:"),
        Line::from(Span::styled(
            format!("   {uri}"),
            Style::default().fg(Color::Green),
        )),
        Line::raw(
            "2. Tap Pair Phone on Android — the 4-group UKEY2 comparison code will appear here automatically.",
        ),
    ];
    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: true }), area);
}

fn render_comparison_active(
    frame: &mut Frame<'_>,
    area: Rect,
    state: &PhoneWizardState,
    now: Instant,
    now_unix_ms: u64,
) {
    let Some(inspection) = &state.snapshot.pairing_inspection else {
        return;
    };
    let remaining = state
        .remaining_pairing_seconds(now, now_unix_ms)
        .unwrap_or(0);

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),
            Constraint::Min(2),
            Constraint::Length(u16::from(state.comparison_input_mode) * 2),
        ])
        .split(area);

    let code_block = Block::default()
        .title(Span::styled(
            format!(
                " Desktop UKEY2 Code ({}:{:02} left · {} tries) ",
                remaining / 60,
                remaining % 60,
                inspection.remaining_wrong_attempts
            ),
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_type(BorderType::Double)
        .border_style(Style::default().fg(Color::Cyan));
    let code_text = Paragraph::new(Line::from(Span::styled(
        inspection.comparison.as_str(),
        Style::default()
            .fg(Color::White)
            .add_modifier(Modifier::BOLD),
    )))
    .alignment(Alignment::Center)
    .block(code_block);
    frame.render_widget(code_text, chunks[0]);

    let instructions = vec![
        Line::raw("Verify every group matches your phone, then tap Codes Match on Android."),
        Line::raw(
            "Confirm on desktop via the native dialog OR press [t] to type your phone's 4 groups here.",
        ),
    ];
    frame.render_widget(
        Paragraph::new(instructions).wrap(Wrap { trim: true }),
        chunks[1],
    );

    if state.comparison_input_mode && chunks[2].height > 0 {
        let entry = Line::from(vec![
            Span::styled(
                "Phone code entry: ",
                Style::default()
                    .fg(Color::Yellow)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!("{}█", state.comparison_input_display()),
                Style::default()
                    .fg(Color::White)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::raw("  (Enter submits · Esc cancels)"),
        ]);
        frame.render_widget(Paragraph::new(entry), chunks[2]);
    }
}

fn render_paired_waiting_cosigner(frame: &mut Frame<'_>, area: Rect) {
    let lines = vec![
        Line::raw(""),
        Line::from(Span::styled(
            "Phone is paired! Waiting for Android Keystore hardware co-signer registration…",
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        )),
        Line::raw("1. Open the Teamy Broker app on your phone and tap Start Approval Connection."),
        Line::raw(
            "2. Once connected, Android automatically registers its ECDSA P-256 hardware co-signer key.",
        ),
        Line::raw(
            "   The SHA-256 fingerprint and `teamy-mft` pin command will appear here automatically.",
        ),
    ];
    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: true }), area);
}

fn render_paired_ready(frame: &mut Frame<'_>, area: Rect, state: &PhoneWizardState) {
    let fingerprint = state
        .snapshot
        .cosigner_info
        .as_ref()
        .and_then(|info| info.spki_sha256.as_deref())
        .map_or_else(
            || "<unavailable>".to_owned(),
            PhoneWizardState::format_spki_fingerprint,
        );
    let mut lines = vec![
        Line::from(Span::styled(
            "Phone paired & Android Keystore ECDSA P-256 co-signer registered!",
            Style::default()
                .fg(Color::Green)
                .add_modifier(Modifier::BOLD),
        )),
        Line::from(Span::styled(
            "Hardware Co-Signer SHA-256 Fingerprint (compare with phone Step 3):",
            Style::default().fg(Color::Cyan),
        )),
    ];
    for fp_line in fingerprint.lines() {
        lines.push(Line::from(Span::styled(
            format!("  {fp_line}"),
            Style::default()
                .fg(Color::White)
                .add_modifier(Modifier::BOLD),
        )));
    }
    lines.push(Line::raw(
        "Press [e] to copy `teamy-mft service upgrade --pin-phone-cosigner-spki <SPKI>`.",
    ));
    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: true }), area);
}

fn render_notice(frame: &mut Frame<'_>, area: Rect, state: &PhoneWizardState) {
    let line = if let Some(busy) = &state.busy_label {
        Line::from(Span::styled(
            format!("Working: {busy}"),
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        ))
    } else if let Some(notice) = &state.notice {
        let color = if state.notice_is_error {
            Color::Yellow
        } else {
            Color::Green
        };
        Line::from(Span::styled(
            notice.as_str(),
            Style::default().fg(color).add_modifier(Modifier::BOLD),
        ))
    } else {
        Line::raw("")
    };
    frame.render_widget(Paragraph::new(line), area);
}

fn render_key_hints(frame: &mut Frame<'_>, area: Rect, state: &PhoneWizardState) {
    let text = if state.confirm_revoke {
        "[y] Confirm revoke  [n/Esc] Cancel  [q] Quit"
    } else if state.comparison_input_mode {
        "Type 16 hex chars from phone  [Backspace] Delete  [Enter] Confirm  [Esc] Back  [Ctrl+C] Quit"
    } else {
        match state.step() {
            PhoneWizardStep::BrokerStopped => "[s] Start broker  [g] Refresh  [q/Esc] Quit",
            PhoneWizardStep::ProfileMissing => "[g] Refresh  [q/Esc] Quit",
            PhoneWizardStep::UnpairedIdle => {
                "[p] Arm pairing  [c] Copy connect URI  [g] Refresh  [q/Esc] Quit"
            }
            PhoneWizardStep::PairingArmed => {
                "[c] Copy connect URI  [x] Cancel attempt  [g] Refresh  [q/Esc] Quit"
            }
            PhoneWizardStep::ComparisonActive => {
                "[t] Type phone code  [c] Copy URI  [x] Cancel attempt  [q/Esc] Quit"
            }
            PhoneWizardStep::PairedWaitingCosigner => {
                "[c] Copy connect URI  [r] Revoke & re-pair  [g] Refresh  [q/Esc] Quit"
            }
            PhoneWizardStep::PairedReady => {
                "[e] Copy upgrade cmd  [c] Copy URI  [r] Revoke & re-pair  [q/Esc] Quit"
            }
        }
    };
    frame.render_widget(
        Paragraph::new(Line::from(Span::styled(
            text,
            Style::default().fg(Color::DarkGray),
        ))),
        area,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::broker::phone::config::PhoneConnectionString;
    use crate::broker::phone::config::phone_profile::synthetic;
    use crate::protocol::PhoneCosignerInfo;
    use crate::protocol::PhoneStatus;
    use crate::protocol::pairing_comparison::PairingInspection;
    use crate::protocol::phone_status::PhoneDiagnostic;
    use crate::protocol::phone_status::PhoneRuntimeState;
    use crate::ui::phone_wizard::PhoneWizardSnapshot;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    fn render_to_string(state: &PhoneWizardState, width: u16, height: u16) -> String {
        let backend = TestBackend::new(width, height);
        let mut terminal = Terminal::new(backend).unwrap();
        let now = Instant::now();
        terminal
            .draw(|frame| PhoneWizardView::render(frame, state, now, 1_000_000))
            .unwrap();
        let buffer = terminal.backend().buffer();
        let mut out = String::new();
        for y in 0..buffer.area.height {
            for x in 0..buffer.area.width {
                out.push_str(buffer[(x, y)].symbol());
            }
            out.push('\n');
        }
        out
    }

    fn base_status(paired: bool, window_open: bool, connected: bool) -> PhoneStatus {
        PhoneStatus {
            paired,
            pairing_window_open: window_open,
            pairing_attempt_id: window_open
                .then(|| "00000000-0000-4000-8000-000000000001".to_owned()),
            listener: true,
            connection: if connected {
                PhoneConnectionState::Connected
            } else {
                PhoneConnectionState::Disconnected
            },
            runtime: PhoneRuntimeState::Running,
            diagnostic: PhoneDiagnostic::default(),
            scope: "persistent-no-vault-preview-v1".into(),
            peer: "redacted".into(),
            pairing_runtime_available: Some(true),
        }
    }

    #[test]
    fn renders_broker_stopped_state() {
        let state = PhoneWizardState::default();
        let screen = render_to_string(&state, 96, 15);
        assert!(screen.contains("Broker: Stopped"), "{screen}");
        assert!(screen.contains("[s] Start broker"), "{screen}");
    }

    #[test]
    fn renders_missing_profile_state() {
        let state = PhoneWizardState::new(PhoneWizardSnapshot {
            broker_running: true,
            profile_configured: false,
            pairing_runtime_available: true,
            phone_status: Some(base_status(false, false, false)),
            ..PhoneWizardSnapshot::default()
        });
        let screen = render_to_string(&state, 96, 15);
        assert!(screen.contains("Profile: Missing"), "{screen}");
        assert!(screen.contains("teamy-broker phone configure"), "{screen}");
    }

    #[test]
    fn renders_missing_pairing_runtime_readiness_checklist() {
        let state = PhoneWizardState::new(PhoneWizardSnapshot {
            broker_running: true,
            profile_configured: true,
            java_available: true,
            pairing_runtime_available: false,
            connection_string: Some(PhoneConnectionString::from_profile(&synthetic())),
            phone_status: Some(base_status(false, false, false)),
            ..PhoneWizardSnapshot::default()
        });
        let screen = render_to_string(&state, 120, 15);
        assert!(screen.contains("Runtime: Missing"), "{screen}");
        assert!(screen.contains("[MISSING] Pairing runtime"), "{screen}");
        assert!(screen.contains("install.ps1"), "{screen}");
    }

    #[test]
    fn renders_armed_pairing_state_with_connection_string() {
        let connection = PhoneConnectionString::from_profile(&synthetic());
        let mut state = PhoneWizardState::new(PhoneWizardSnapshot {
            broker_running: true,
            profile_configured: true,
            java_available: true,
            pairing_runtime_available: true,
            connection_string: Some(connection),
            phone_status: Some(base_status(false, true, false)),
            ..PhoneWizardSnapshot::default()
        });
        state.mark_armed_now(Instant::now());
        let screen = render_to_string(&state, 120, 15);
        assert!(screen.contains("Pairing window armed"), "{screen}");
        assert!(screen.contains("teamy-broker-connect://v1?"), "{screen}");
        assert!(screen.contains("[c] Copy connect URI"), "{screen}");
    }

    #[test]
    fn renders_active_four_group_comparison_state() {
        let state = PhoneWizardState::new(PhoneWizardSnapshot {
            broker_running: true,
            profile_configured: true,
            java_available: true,
            pairing_runtime_available: true,
            connection_string: Some(PhoneConnectionString::from_profile(&synthetic())),
            phone_status: Some(base_status(false, true, false)),
            pairing_inspection: Some(PairingInspection {
                attempt_id: "00000000-0000-4000-8000-000000000001".into(),
                expires_unix_ms: 1_120_000,
                comparison: "ABCD 1234 DCBA 5678".into(),
                remaining_wrong_attempts: 3,
            }),
            ..PhoneWizardSnapshot::default()
        });
        let screen = render_to_string(&state, 100, 16);
        assert!(screen.contains("ABCD 1234 DCBA 5678"), "{screen}");
        assert!(screen.contains("Desktop UKEY2 Code"), "{screen}");
        assert!(screen.contains("[t] Type phone code"), "{screen}");
    }

    #[test]
    fn renders_paired_waiting_for_cosigner_state() {
        let state = PhoneWizardState::new(PhoneWizardSnapshot {
            broker_running: true,
            profile_configured: true,
            java_available: true,
            pairing_runtime_available: true,
            phone_status: Some(base_status(true, false, false)),
            cosigner_info: Some(PhoneCosignerInfo {
                paired: true,
                registered: false,
                spki_b64: None,
                spki_sha256: None,
            }),
            ..PhoneWizardSnapshot::default()
        });
        let screen = render_to_string(&state, 100, 15);
        assert!(screen.contains("Waiting for Android Keystore"), "{screen}");
        assert!(screen.contains("[r] Revoke"), "{screen}");
    }

    #[test]
    fn renders_paired_cosigner_ready_with_fingerprint_and_upgrade_hint() {
        let state = PhoneWizardState::new(PhoneWizardSnapshot {
            broker_running: true,
            profile_configured: true,
            java_available: true,
            pairing_runtime_available: true,
            phone_status: Some(base_status(true, false, true)),
            cosigner_info: Some(PhoneCosignerInfo {
                paired: true,
                registered: true,
                spki_b64: Some("SyntheticSpkiBase64==".into()),
                spki_sha256: Some("deadbeef".repeat(8)),
            }),
            ..PhoneWizardSnapshot::default()
        });
        let screen = render_to_string(&state, 100, 15);
        assert!(screen.contains("Phone: Paired · Connected"), "{screen}");
        assert!(screen.contains("DEAD BEEF DEAD BEEF"), "{screen}");
        assert!(screen.contains("[e] Copy upgrade cmd"), "{screen}");
    }

    #[test]
    fn renders_cleanly_at_tiny_terminal_heights() {
        let state = PhoneWizardState::new(PhoneWizardSnapshot {
            broker_running: true,
            profile_configured: true,
            java_available: true,
            pairing_runtime_available: true,
            phone_status: Some(base_status(false, true, false)),
            pairing_inspection: Some(PairingInspection {
                attempt_id: "00000000-0000-4000-8000-000000000001".into(),
                expires_unix_ms: 1_060_000,
                comparison: "1111 2222 3333 4444".into(),
                remaining_wrong_attempts: 3,
            }),
            ..PhoneWizardSnapshot::default()
        });
        for (width, height) in [(60, 4), (40, 2), (24, 1)] {
            let screen = render_to_string(&state, width, height);
            assert!(
                !screen.trim().is_empty(),
                "empty render at {width}x{height}"
            );
        }
    }
}
