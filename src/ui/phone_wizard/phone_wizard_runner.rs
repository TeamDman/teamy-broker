use super::PhoneWizardAction;
use super::PhoneWizardReport;
use super::PhoneWizardRequest;
use super::PhoneWizardSnapshot;
use super::PhoneWizardState;
use super::PhoneWizardView;
use crate::broker::phone::config::PhoneConnectionString;
use crate::broker::phone::config::PhoneProfile;
use crate::broker::phone::pairing::pairing_runtime::PairingRuntime;
use crate::cli::log_format::LogFormat;
use crate::paths::AppHome;
use crate::platform::clipboard;
use crate::platform::detached_process;
use crate::platform::interactive_desktop;
use crate::platform::user_setup;
use crate::protocol::pairing_comparison::PairingCode;
use crate::protocol::wire;
use crate::sdk::Client;
use crate::terminal::InlineTerminal;
use crate::terminal::TerminalLoggingHandle;
use crossterm::event;
use crossterm::event::Event;
use crossterm::terminal as crossterm_terminal;
use std::env;
use std::io;
use std::io::BufWriter;
use std::io::IsTerminal;
use std::time::Duration;
use std::time::Instant;
use teamy_cancellation::CancellationToken;
use tokio::sync::mpsc;
use tokio::time;
use tokio::time::MissedTickBehavior;

const WIZARD_VIEWPORT_HEIGHT: u16 = 15;
const UI_TICK_INTERVAL: Duration = Duration::from_millis(60);
const POLL_INTERVAL: Duration = Duration::from_millis(500);

enum BackgroundEvent {
    Refreshed(Box<PhoneWizardSnapshot>),
    ActionFinished {
        notice: String,
        is_error: bool,
        armed: bool,
    },
}

/// Runs `teamy-broker phone wizard` either in an interactive inline Ratatui viewport on `stderr`
/// (with native scrollback logs above it) or as a non-interactive guided status report.
#[derive(Debug, Clone, Copy, Default)]
pub struct PhoneWizardRunner;

impl PhoneWizardRunner {
    /// Execute the phone wizard, returning `(report, ran_interactive_ui)`.
    ///
    /// # Errors
    /// Returns errors on cancellation before startup, fatal broker client construction failure,
    /// or terminal restoration failure.
    pub async fn run(
        request: PhoneWizardRequest,
        cancellation: CancellationToken,
        supplied_client: Option<Client>,
        terminal_logging: &TerminalLoggingHandle,
    ) -> eyre::Result<(PhoneWizardReport, bool)> {
        crate::bail_if_cancelled(&cancellation)?;
        let client = supplied_client
            .map_or_else(|| Client::new(None), Ok)?
            .with_deadlines(Duration::from_secs(5), Duration::from_secs(10));
        let home = match request.app_home {
            Some(home) => Some(home),
            None => AppHome::resolve().ok(),
        };

        let initial = collect_snapshot(&client, home.as_ref()).await;
        let interactive = !request.no_ui
            && terminal_logging.log_format() == LogFormat::Text
            && io::stdin().is_terminal()
            && io::stderr().is_terminal();

        if !interactive {
            let state = PhoneWizardState::new(initial);
            return Ok((state.to_report(), false));
        }

        let rows = crossterm_terminal::size().map_or(WIZARD_VIEWPORT_HEIGHT, |(_, rows)| rows);
        let height = rows.clamp(1, WIZARD_VIEWPORT_HEIGHT);

        // Buffer tracing stderr records BEFORE entering raw mode so nothing corrupts the viewport.
        terminal_logging.set_active(true);
        let mut terminal = match InlineTerminal::open(BufWriter::new(io::stderr()), height) {
            Ok(terminal) => terminal,
            Err(error) => {
                terminal_logging.set_active(false);
                let _ = terminal_logging.flush_remaining_to_stderr();
                tracing::warn!(
                    %error,
                    "Failed to open inline stderr terminal; falling back to plain status output"
                );
                let state = PhoneWizardState::new(initial);
                return Ok((state.to_report(), false));
            }
        };

        let mut state = PhoneWizardState::new(initial);
        let loop_result = run_interactive_loop(
            &mut terminal,
            &mut state,
            &client,
            home.as_ref(),
            &cancellation,
            terminal_logging,
        )
        .await;

        let final_flush = flush_logs_above_viewport(&mut terminal, terminal_logging, &mut state);
        let restored = terminal.close();
        terminal_logging.set_active(false);
        let post_close_flush = terminal_logging.flush_remaining_to_stderr();

        loop_result?;
        final_flush?;
        restored?;
        post_close_flush?;
        Ok((state.to_report(), true))
    }
}

async fn run_interactive_loop<W: io::Write>(
    terminal: &mut InlineTerminal<W>,
    state: &mut PhoneWizardState,
    client: &Client,
    home: Option<&AppHome>,
    cancellation: &CancellationToken,
    terminal_logging: &TerminalLoggingHandle,
) -> eyre::Result<()> {
    let (tx, mut rx) = mpsc::channel::<BackgroundEvent>(16);
    let mut refresh_in_flight = false;
    let mut last_poll = Instant::now();
    let mut ticks = time::interval(UI_TICK_INTERVAL);
    ticks.set_missed_tick_behavior(MissedTickBehavior::Skip);

    loop {
        if cancellation.is_cancelled() {
            break;
        }
        ticks.tick().await;

        while let Ok(bg) = rx.try_recv() {
            match bg {
                BackgroundEvent::Refreshed(snapshot) => {
                    refresh_in_flight = false;
                    let was_registered = state
                        .snapshot
                        .cosigner_info
                        .as_ref()
                        .is_some_and(|info| info.registered);
                    let now_registered = snapshot
                        .cosigner_info
                        .as_ref()
                        .is_some_and(|info| info.registered);
                    state.apply_snapshot(*snapshot);
                    if !was_registered && now_registered {
                        tracing::info!("Phone hardware ECDSA P-256 co-signer key registered");
                        state.set_notice(
                            "Hardware co-signer key registered! Press [e] to copy the upgrade command.",
                            false,
                        );
                    }
                }
                BackgroundEvent::ActionFinished {
                    notice,
                    is_error,
                    armed,
                } => {
                    state.busy_label = None;
                    if armed {
                        state.mark_armed_now(Instant::now());
                    }
                    state.set_notice(notice, is_error);
                    if !refresh_in_flight {
                        refresh_in_flight = true;
                        last_poll = Instant::now();
                        spawn_refresh(client.clone(), home.cloned(), tx.clone());
                    }
                }
            }
        }

        // Drain Crossterm key events via bounded nonblocking poll (never a background EventStream).
        let mut quit = false;
        for _ in 0..32 {
            match event::poll(Duration::ZERO) {
                Ok(true) => {
                    if let Ok(Event::Key(key)) = event::read()
                        && let Some(action) = state.handle_key(key)
                    {
                        if matches!(action, PhoneWizardAction::Quit) {
                            quit = true;
                            break;
                        }
                        if matches!(action, PhoneWizardAction::Cancel) {
                            cancellation.request_cancel("Phone wizard cancelled by user");
                            quit = true;
                            break;
                        }
                        dispatch_action(
                            action,
                            state,
                            client,
                            home,
                            &tx,
                            &mut refresh_in_flight,
                            &mut last_poll,
                        );
                    }
                }
                Ok(false) | Err(_) => break,
            }
        }
        if quit || cancellation.is_cancelled() {
            break;
        }

        if !refresh_in_flight && state.busy_label.is_none() && last_poll.elapsed() >= POLL_INTERVAL
        {
            refresh_in_flight = true;
            last_poll = Instant::now();
            spawn_refresh(client.clone(), home.cloned(), tx.clone());
        }

        flush_logs_above_viewport(terminal, terminal_logging, state)?;
        let now = Instant::now();
        let now_unix_ms = wire::unix_ms().unwrap_or(0);
        if let Some(active) = terminal.terminal_mut() {
            active.draw(|frame| PhoneWizardView::render(frame, state, now, now_unix_ms))?;
        }
    }

    Ok(())
}

fn dispatch_action(
    action: PhoneWizardAction,
    state: &mut PhoneWizardState,
    client: &Client,
    home: Option<&AppHome>,
    tx: &mpsc::Sender<BackgroundEvent>,
    refresh_in_flight: &mut bool,
    last_poll: &mut Instant,
) {
    match action {
        PhoneWizardAction::Quit | PhoneWizardAction::Cancel => {}
        PhoneWizardAction::Refresh => {
            if !*refresh_in_flight {
                *refresh_in_flight = true;
                *last_poll = Instant::now();
                spawn_refresh(client.clone(), home.cloned(), tx.clone());
            }
        }
        PhoneWizardAction::CopyConnectionString => {
            if let Some(uri) = state.connection_uri_string() {
                match clipboard::copy_text(&uri) {
                    Ok(()) => {
                        tracing::info!("Copied phone connection string to Windows clipboard");
                        state.set_notice(
                            "Copied teamy-broker-connect:// URI to clipboard — paste in Android Step 1.",
                            false,
                        );
                    }
                    Err(error) => {
                        tracing::warn!(%error, "Failed to copy connection string to clipboard");
                        state.set_notice(format!("Clipboard copy failed: {error}"), true);
                    }
                }
            }
        }
        PhoneWizardAction::CopyUpgradeCommand => {
            if let Some(command) = state.upgrade_command() {
                match clipboard::copy_text(&command) {
                    Ok(()) => {
                        tracing::info!("Copied teamy-mft co-signer pin command to clipboard");
                        state.set_notice(
                            "Copied `teamy-mft service upgrade --pin-phone-cosigner-spki ...` to clipboard.",
                            false,
                        );
                    }
                    Err(error) => {
                        tracing::warn!(%error, "Failed to copy upgrade command to clipboard");
                        state.set_notice(format!("Clipboard copy failed: {error}"), true);
                    }
                }
            }
        }
        PhoneWizardAction::StartBroker => {
            state.busy_label = Some("Starting teamy-broker daemon…".to_owned());
            spawn_start_broker(client.clone(), tx.clone());
        }
        PhoneWizardAction::ArmPairing => {
            state.busy_label = Some("Arming 5-minute pairing window…".to_owned());
            spawn_arm_pairing(client.clone(), tx.clone());
        }
        PhoneWizardAction::ConfirmComparison { attempt_id, code } => {
            state.busy_label = Some("Submitting pairing code confirmation…".to_owned());
            spawn_confirm_comparison(client.clone(), attempt_id, code, tx.clone());
        }
        PhoneWizardAction::CancelPairing { attempt_id } => {
            state.busy_label = Some("Cancelling pairing attempt…".to_owned());
            spawn_cancel_pairing(client.clone(), attempt_id, tx.clone());
        }
        PhoneWizardAction::RevokePhone => {
            state.busy_label = Some("Revoking paired phone identity…".to_owned());
            spawn_revoke_phone(client.clone(), tx.clone());
        }
    }
}

fn spawn_start_broker(client: Client, tx: mpsc::Sender<BackgroundEvent>) {
    tokio::spawn(async move {
        let (notice, is_error) = match start_broker_daemon(&client).await {
            Ok(()) => {
                tracing::info!("Broker daemon started from phone wizard");
                ("Broker daemon is running.".to_owned(), false)
            }
            Err(error) => {
                tracing::warn!(%error, "Failed to start broker daemon from wizard");
                (format!("Could not start broker: {error}"), true)
            }
        };
        let _ = tx
            .send(BackgroundEvent::ActionFinished {
                notice,
                is_error,
                armed: false,
            })
            .await;
    });
}

fn spawn_arm_pairing(client: Client, tx: mpsc::Sender<BackgroundEvent>) {
    tokio::spawn(async move {
        let (notice, is_error, armed) = match client.phone_control("phone-pair").await {
            Ok(_) => {
                tracing::info!("Armed 5-minute phone pairing window");
                (
                    "Pairing window armed for 5 minutes. Tap Pair Phone on Android.".to_owned(),
                    false,
                    true,
                )
            }
            Err(error) => {
                tracing::warn!(%error, "Failed to arm phone pairing window");
                (format!("Failed to arm pairing: {error}"), true, false)
            }
        };
        let _ = tx
            .send(BackgroundEvent::ActionFinished {
                notice,
                is_error,
                armed,
            })
            .await;
    });
}

fn spawn_confirm_comparison(
    client: Client,
    attempt_id: String,
    code: PairingCode,
    tx: mpsc::Sender<BackgroundEvent>,
) {
    tokio::spawn(async move {
        let (notice, is_error) = match client
            .with_deadlines(Duration::from_secs(5), Duration::from_secs(5))
            .pairing_confirm(&attempt_id, &code)
            .await
        {
            Ok(result) if result.accepted => {
                tracing::info!("Pairing comparison confirmed from phone wizard");
                (
                    "Codes matched! Completing certificate enrollment…".to_owned(),
                    false,
                )
            }
            Ok(_) => {
                tracing::warn!("Pairing comparison code did not match");
                (
                    "Code did not match — verify the phone screen and retry.".to_owned(),
                    true,
                )
            }
            Err(error) => {
                tracing::warn!(%error, "Pairing confirmation failed");
                (format!("Pairing confirmation failed: {error}"), true)
            }
        };
        let _ = tx
            .send(BackgroundEvent::ActionFinished {
                notice,
                is_error,
                armed: false,
            })
            .await;
    });
}

fn spawn_cancel_pairing(client: Client, attempt_id: String, tx: mpsc::Sender<BackgroundEvent>) {
    tokio::spawn(async move {
        let (notice, is_error) = match client.pairing_cancel(&attempt_id).await {
            Ok(_) => {
                tracing::info!("Cancelled active phone pairing attempt");
                ("Pairing attempt cancelled.".to_owned(), false)
            }
            Err(error) => {
                tracing::warn!(%error, "Failed to cancel pairing attempt");
                (format!("Cancel failed: {error}"), true)
            }
        };
        let _ = tx
            .send(BackgroundEvent::ActionFinished {
                notice,
                is_error,
                armed: false,
            })
            .await;
    });
}

fn spawn_revoke_phone(client: Client, tx: mpsc::Sender<BackgroundEvent>) {
    tokio::spawn(async move {
        let (notice, is_error) = match client.phone_control("phone-revoke").await {
            Ok(_) => {
                tracing::info!("Revoked paired phone identity from wizard");
                (
                    "Phone identity revoked. Also tap Forget on Android, then press [p] to pair."
                        .to_owned(),
                    false,
                )
            }
            Err(error) => {
                tracing::warn!(%error, "Failed to revoke paired phone identity");
                (format!("Revoke failed: {error}"), true)
            }
        };
        let _ = tx
            .send(BackgroundEvent::ActionFinished {
                notice,
                is_error,
                armed: false,
            })
            .await;
    });
}

fn spawn_refresh(client: Client, home: Option<AppHome>, tx: mpsc::Sender<BackgroundEvent>) {
    tokio::spawn(async move {
        let snapshot = collect_snapshot(&client, home.as_ref()).await;
        let _ = tx
            .send(BackgroundEvent::Refreshed(Box::new(snapshot)))
            .await;
    });
}

async fn collect_snapshot(client: &Client, home: Option<&AppHome>) -> PhoneWizardSnapshot {
    let profile = home.and_then(|dir| PhoneProfile::load(dir).ok());
    let profile_configured = profile.is_some();
    let java_available = profile
        .as_ref()
        .is_some_and(|loaded| loaded.java.as_path().is_file());
    let local_runtime_available = PairingRuntime::installed_available();
    let connection_string = profile.as_ref().map(PhoneConnectionString::from_profile);

    let (broker_running, broker_error) = match client.status().await {
        Ok(status) => (status.running, None),
        Err(error) => (false, Some(error.to_string())),
    };

    if !broker_running {
        return PhoneWizardSnapshot {
            broker_running: false,
            broker_error,
            profile_configured,
            java_available,
            pairing_runtime_available: local_runtime_available,
            connection_string,
            phone_status: None,
            pairing_inspection: None,
            cosigner_info: None,
        };
    }

    let phone_status = client.phone_control("phone-status").await.ok();
    let pairing_runtime_available = phone_status
        .as_ref()
        .and_then(|status| status.pairing_runtime_available)
        .unwrap_or(local_runtime_available);
    let pairing_inspection = match phone_status
        .as_ref()
        .filter(|status| status.pairing_window_open)
        .and_then(|status| status.pairing_attempt_id.as_deref())
    {
        Some(attempt_id) => client.pairing_inspect(attempt_id).await.ok(),
        None => None,
    };
    let cosigner_info = if phone_status.as_ref().is_some_and(|status| status.paired) {
        client.phone_cosigner_export().await.ok()
    } else {
        None
    };

    PhoneWizardSnapshot {
        broker_running: true,
        broker_error: None,
        profile_configured,
        java_available,
        pairing_runtime_available,
        connection_string,
        phone_status,
        pairing_inspection,
        cosigner_info,
    }
}

async fn start_broker_daemon(client: &Client) -> eyre::Result<()> {
    let _setup = user_setup::require_for_current_user()?;
    interactive_desktop::ensure_interactive_desktop()?;
    if client.status().await?.running {
        return Ok(());
    }
    let exe =
        env::current_exe().map_err(|_redacted| eyre::eyre!("broker executable unavailable"))?;
    detached_process::spawn(&exe, &["serve".to_owned()])?;
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if client.status().await?.running {
            return Ok(());
        }
        eyre::ensure!(
            Instant::now() < deadline,
            "broker readiness deadline exceeded"
        );
        time::sleep(Duration::from_millis(50)).await;
    }
}

fn flush_logs_above_viewport<W: io::Write>(
    terminal: &mut InlineTerminal<W>,
    terminal_logging: &TerminalLoggingHandle,
    state: &mut PhoneWizardState,
) -> io::Result<()> {
    let snapshot = terminal_logging.snapshot(64)?;
    state.dropped_log_records = snapshot.evicted;
    if snapshot.entries.is_empty() {
        return Ok(());
    }
    let last_sequence = snapshot.entries.last().map_or(0, |entry| entry.sequence);
    let records: Vec<String> = snapshot
        .entries
        .into_iter()
        .map(|entry| entry.text)
        .collect();
    terminal.print_logs(&records)?;
    terminal_logging.acknowledge(last_sequence)?;
    Ok(())
}
