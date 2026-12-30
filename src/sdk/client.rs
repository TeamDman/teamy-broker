use crate::platform::cache_reader;
use crate::platform::detached_process;
use crate::platform::identity;
use crate::platform::interactive_desktop;
use crate::platform::user_setup;
use crate::protocol::APPROVAL_DIALOG_MAX_TIMEOUT_SECONDS;
use crate::protocol::Hello;
use crate::protocol::Request;
use crate::protocol::Response;
use crate::protocol::{self};
use std::env;
use std::ffi::OsStr;
use std::fmt;
use std::io;
use std::path::Path;
use std::path::PathBuf;
use std::time::Duration;
use std::time::Instant;
use tokio::net::windows::named_pipe::ClientOptions;
use tokio::net::windows::named_pipe::NamedPipeClient;
use tokio::time::sleep;
use tokio::time::timeout;

const BROKER_EXECUTABLE_NAME: &str = "teamy-broker.exe";

#[derive(Clone)]
enum AutostartMode {
    Disabled,
    Explicit(PathBuf),
    Discover,
}

#[derive(Clone)]
pub struct Client {
    endpoint: String,
    custom_endpoint: bool,
    start_arguments: Vec<String>,
    autostart: AutostartMode,
    readiness: Duration,
    pub(super) request_timeout: Duration,
}
impl fmt::Debug for Client {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Client([redacted configuration])")
    }
}
impl Client {
    /// Explicit executable enables autostart. None never spawns or falls back.
    /// # Errors
    ///
    /// Returns an error if the current user's identity cannot be resolved.
    pub fn new(broker_executable: Option<PathBuf>) -> eyre::Result<Self> {
        Ok(Self {
            endpoint: identity::endpoint()?,
            custom_endpoint: false,
            start_arguments: vec!["serve".into()],
            autostart: broker_executable.map_or(AutostartMode::Disabled, AutostartMode::Explicit),
            readiness: Duration::from_secs(10),
            request_timeout: Duration::from_secs(APPROVAL_DIALOG_MAX_TIMEOUT_SECONDS + 130),
        })
    }

    /// Enable automatic discovery and detached startup of `teamy-broker.exe` when not running.
    ///
    /// If a compatible broker is already listening on the endpoint, it is reused without
    /// searching `PATH`.
    ///
    /// # Errors
    ///
    /// Returns an error if the current user's identity cannot be resolved.
    pub fn autostart() -> eyre::Result<Self> {
        Ok(Self {
            endpoint: identity::endpoint()?,
            custom_endpoint: false,
            start_arguments: vec!["serve".into()],
            autostart: AutostartMode::Discover,
            readiness: Duration::from_secs(10),
            request_timeout: Duration::from_secs(APPROVAL_DIALOG_MAX_TIMEOUT_SECONDS + 130),
        })
    }

    /// Locate an installed `teamy-broker.exe` alongside the current executable or on `PATH`.
    ///
    /// Relative `PATH` entries are skipped so the current working directory cannot hijack startup.
    ///
    /// # Errors
    ///
    /// Returns an error when no absolute `teamy-broker.exe` file can be located.
    pub fn discover_executable() -> eyre::Result<PathBuf> {
        let current_exe = env::current_exe().ok();
        let path_var = env::var_os("PATH");
        discover_executable_in(current_exe.as_deref(), path_var.as_deref())
    }

    fn resolve_autostart_executable(&self) -> eyre::Result<PathBuf> {
        match &self.autostart {
            AutostartMode::Disabled => {
                Err(eyre::eyre!("broker unavailable; autostart not configured"))
            }
            AutostartMode::Explicit(path) => Ok(path.clone()),
            AutostartMode::Discover => Self::discover_executable(),
        }
    }
    #[must_use]
    pub fn with_deadlines(mut self, readiness: Duration, request: Duration) -> Self {
        self.readiness = readiness;
        self.request_timeout = request;
        self
    }
    /// Explicit alternate endpoint for isolated synthetic tests.
    #[must_use]
    pub fn with_endpoint(mut self, endpoint: String) -> Self {
        self.endpoint = endpoint;
        self.custom_endpoint = true;
        self
    }
    /// Arguments to the explicitly selected local executable, never a broker-side proxy.
    #[must_use]
    pub fn with_start_arguments(mut self, arguments: Vec<String>) -> Self {
        self.start_arguments = arguments;
        self
    }
    pub(super) async fn connect(
        &self,
        start: bool,
        require_capability: Option<&str>,
    ) -> eyre::Result<NamedPipeClient> {
        timeout(self.readiness, async {
            let mut attempted = false;
            loop {
                match ClientOptions::new().open(&self.endpoint) {
                    Ok(mut pipe) => {
                        let hello: Hello = protocol::wire::read(&mut pipe)
                            .await
                            .map_err(|_redacted_error| eyre::eyre!("broker handshake failed"))?;
                        eyre::ensure!(
                            hello.compatible(),
                            "incompatible broker; refusing autostart"
                        );
                        eyre::ensure!(
                            require_capability.is_none()
                                || hello
                                    .capabilities
                                    .iter()
                                    .any(|cap| Some(cap.as_str()) == require_capability),
                            match require_capability {
                                Some("shutdown-state-v1") => {
                                    "broker shutdown status unsupported; update broker explicitly"
                                }
                                Some(protocol::REMEMBERED_GRANTS_CAPABILITY) => {
                                    "broker remembered grants unsupported; update broker explicitly"
                                }
                                Some(protocol::SIGN_ARTIFACT_CAPABILITY) => {
                                    "broker artifact signing unsupported; update broker explicitly"
                                }
                                Some(protocol::SIGN_TLS_CAPABILITY) => {
                                    "broker local TLS certificate signing unsupported; update broker explicitly"
                                }
                                Some(protocol::PHONE_COSIGN_CAPABILITY) => {
                                    "broker phone co-signing unsupported; update broker explicitly"
                                }
                                _ => {
                                    "broker approval preview unsupported; update broker explicitly"
                                }
                            }
                        );
                        let peer = Hello {
                            version: protocol::VERSION,
                            capabilities: protocol::CAPABILITIES
                                .iter()
                                .copied()
                                .chain([protocol::VARIABLE_LEASE_CAPABILITY])
                                .chain(require_capability)
                                .map(str::to_string)
                                .collect(),
                            instance_id: String::new(),
                        };
                        protocol::wire::write(&mut pipe, &peer).await?;
                        return Ok(pipe);
                    }
                    Err(e) if matches!(e.raw_os_error(), Some(2 | 231)) => {
                        if e.raw_os_error() == Some(2) && start && !attempted {
                            let exe = self.resolve_autostart_executable()?;
                            if !self.custom_endpoint {
                                preflight_production_autostart()?;
                            }
                            detached_process::spawn(&exe, &self.start_arguments)?;
                            attempted = true;
                        }
                        if !start && e.raw_os_error() == Some(2) {
                            eyre::bail!("broker unavailable");
                        }
                        sleep(Duration::from_millis(25)).await;
                    }
                    Err(error) => return Err(connection_error(&error)),
                }
            }
        })
        .await
        .map_err(|_redacted_error| eyre::eyre!("broker readiness deadline exceeded"))?
    }
    /// Obtain an exact item through native preflight and the broker's fixed op-read adapter.
    /// # Errors
    ///
    /// Fails on invalid metadata, incompatible IPC, denial, timeout, or expired lease.
    pub async fn acquire(&self, request: protocol::AcquireRequest) -> eyre::Result<super::Secret> {
        self.acquire_mode(request, false).await
    }
    /// # Errors
    /// Uses the explicit fixture operation; fails closed on absent/expired/consumed grant.
    pub async fn acquire_fixture(
        &self,
        request: protocol::AcquireRequest,
    ) -> eyre::Result<super::Secret> {
        self.acquire_mode(request, true).await
    }
    async fn acquire_mode(
        &self,
        request: protocol::AcquireRequest,
        fixture: bool,
    ) -> eyre::Result<super::Secret> {
        request.validate()?;
        let started = Instant::now();
        timeout(self.request_timeout, async {
            let mut pipe = self
                .connect(
                    !fixture,
                    fixture.then_some("isolated-credential-fixture-v1"),
                )
                .await?;
            protocol::wire::write(
                &mut pipe,
                &Request {
                    operation: if fixture {
                        "acquire-fixture"
                    } else {
                        "acquire"
                    }
                    .into(),
                    acquire: Some(request),
                    lease_id: None,
                },
            )
            .await?;
            let reply: Response =
                protocol::wire::read(&mut pipe)
                    .await
                    .map_err(|_redacted_error| {
                        eyre::Report::new(protocol::FailureKind::RequestFailed)
                    })?;
            if reply.code != "granted" {
                return Err(reply
                    .failure
                    .unwrap_or(protocol::FailureKind::RequestFailed)
                    .into());
            }
            eyre::ensure!(reply.failure.is_none(), "invalid granted response");
            let bytes = protocol::wire::read_secret(&mut pipe).await?;
            super::Secret::new(
                bytes,
                reply
                    .expires_unix_ms
                    .ok_or_else(|| eyre::eyre!("missing lease deadline"))?,
                reply
                    .lease_id
                    .ok_or_else(|| eyre::eyre!("missing lease ID"))?,
                started,
                reply
                    .remaining_millis
                    .ok_or_else(|| eyre::eyre!("missing lease duration"))?,
            )
        })
        .await
        .map_err(|_redacted_error| eyre::Report::new(protocol::FailureKind::RequestTimedOut))?
    }
    /// Read only the selected persistent provider, with live lease validation on both sides of the read.
    /// No autostart, new item approval, or fallback is attempted.
    /// # Errors
    ///
    /// Fails closed on missing storage, stale generation, purge, broker restart, expiry or I/O failure.
    pub async fn load_cached(
        &self,
        backend: protocol::Backend,
        lease_id: String,
    ) -> eyre::Result<super::Secret> {
        backend.validate()?;
        eyre::ensure!(
            backend != protocol::Backend::Memory,
            "explicit persistent provider required"
        );
        let started = Instant::now();
        let first = self
            .control(Request::control("validate", Some(lease_id.clone())))
            .await?;
        let envelope =
            cache_reader::read(&backend)?.ok_or_else(|| eyre::eyre!("cache unavailable"))?;
        eyre::ensure!(
            envelope.len() >= 32 && &envelope[..8] == b"TEAMYB01",
            "invalid cache envelope"
        );
        eyre::ensure!(
            uuid::Uuid::from_slice(&envelope[8..24])?.to_string() == lease_id,
            "stale cache generation"
        );
        let expiry = u64::from_be_bytes(envelope[24..32].try_into()?);
        eyre::ensure!(
            first.expires_unix_ms == Some(expiry),
            "cache deadline mismatch"
        );
        let second = self
            .control(Request::control("validate", Some(lease_id.clone())))
            .await?;
        eyre::ensure!(
            second.expires_unix_ms == Some(expiry),
            "cache lease changed"
        );
        super::Secret::new(
            zeroize::Zeroizing::new(envelope[32..].to_vec()),
            expiry,
            lease_id,
            started,
            second
                .remaining_millis
                .ok_or_else(|| eyre::eyre!("missing lease duration"))?,
        )
    }
    async fn control(&self, request: Request) -> eyre::Result<Response> {
        self.control_with_start(request, false).await
    }

    async fn control_with_start(&self, request: Request, start: bool) -> eyre::Result<Response> {
        request.validate()?;
        timeout(self.request_timeout, async {
            let mut pipe = self
                .connect(
                    start,
                    matches!(request.operation.as_str(), "stop" | "stop-force")
                        .then_some("shutdown-state-v1"),
                )
                .await?;
            protocol::wire::write(&mut pipe, &request).await?;
            let response: Response = protocol::wire::read(&mut pipe).await?;
            if response.code != "ok" {
                if let Some(failure) = response.failure {
                    return Err(failure.into());
                }
                eyre::bail!("broker control failed");
            }
            Ok(response)
        })
        .await
        .map_err(|_redacted_error| eyre::eyre!("broker control timeout"))?
    }

    /// Ensure the broker daemon is running and compatible, starting it detached when autostart is configured.
    ///
    /// # Errors
    ///
    /// Returns an error if autostart is disabled or `teamy-broker.exe` cannot be located,
    /// first-time setup or interactive desktop preflight fails, an incompatible broker is running,
    /// or the daemon does not become ready before the readiness deadline.
    pub async fn ensure_running(&self) -> eyre::Result<protocol::Status> {
        let response = self
            .control_with_start(Request::control("status", None), true)
            .await?;
        normalize_status(response)
    }

    /// Redacted counts; absent endpoint is stopped. No autostart.
    /// # Errors
    ///
    /// Returns errors for incompatible, inaccessible, or unresponsive brokers.
    pub async fn status(&self) -> eyre::Result<protocol::Status> {
        match self.control(Request::control("status", None)).await {
            Ok(response) => normalize_status(response),
            Err(e) if e.to_string() == "broker unavailable" => Ok(protocol::Status::stopped()),
            Err(e) => Err(e),
        }
    }
    /// Purge a specific lease or all leases, without revoking caller copies or upstream tokens.
    /// # Errors
    ///
    /// Returns an error if the broker or persistent cleanup is unavailable.
    pub async fn purge(&self, id: Option<String>) -> eyre::Result<()> {
        self.control(Request::control("purge", id)).await?;
        Ok(())
    }
    /// Gracefully stop and wait for the endpoint to disappear.
    /// # Errors
    ///
    /// Returns an error if cleanup fails or the shutdown deadline is exceeded.
    pub async fn stop(&self) -> eyre::Result<()> {
        self.stop_operation("stop").await
    }
    /// Explicit maintenance override: interrupts current work and discards cached leases.
    /// # Errors
    /// Returns an error if cleanup fails or shutdown times out.
    pub async fn stop_force(&self) -> eyre::Result<()> {
        self.stop_operation("stop-force").await
    }
    async fn stop_operation(&self, operation: &str) -> eyre::Result<()> {
        self.control(Request::control(operation, None)).await?;
        let deadline = Instant::now() + self.readiness;
        loop {
            match ClientOptions::new().open(&self.endpoint) {
                Err(e) if e.raw_os_error() == Some(2) => return Ok(()),
                _ => {
                    eyre::ensure!(
                        Instant::now() < deadline,
                        "broker shutdown deadline exceeded"
                    );
                    sleep(Duration::from_millis(25)).await;
                }
            }
        }
    }
}

fn normalize_status(response: Response) -> eyre::Result<protocol::Status> {
    let mut status = response
        .status
        .ok_or_else(|| eyre::eyre!("missing status"))?;
    if !status.shutdown_state_available {
        status.safe_to_stop = false;
        status.would_discard_cached_leases = status.active_leases != 0;
        status.stop_reasons = vec![protocol::stop_reason::StopReason::StatusUnavailable];
    }
    Ok(status)
}

fn discover_executable_in(
    current_exe: Option<&Path>,
    path_var: Option<&OsStr>,
) -> eyre::Result<PathBuf> {
    if let Some(dir) = current_exe.and_then(Path::parent) {
        let sibling = dir.join(BROKER_EXECUTABLE_NAME);
        if sibling.is_absolute() && sibling.is_file() {
            return Ok(sibling);
        }
    }
    if let Some(paths) = path_var {
        for dir in env::split_paths(paths) {
            if !dir.is_absolute() {
                continue;
            }
            let candidate = dir.join(BROKER_EXECUTABLE_NAME);
            if candidate.is_file() {
                return Ok(candidate);
            }
        }
    }
    Err(eyre::eyre!(
        "broker executable not found; install {BROKER_EXECUTABLE_NAME} on PATH or alongside this app"
    ))
}

fn preflight_production_autostart() -> eyre::Result<()> {
    let _setup = user_setup::require_for_current_user()?;
    interactive_desktop::ensure_interactive_desktop()
}

fn connection_error(error: &io::Error) -> eyre::Report {
    if error.raw_os_error() == Some(5) {
        eyre::eyre!("broker access denied")
    } else {
        eyre::eyre!("broker connection failed")
    }
}

#[cfg(test)]
mod connection_error_tests {
    use std::env;
    use std::fs;
    use std::io;
    use std::path::Path;
    use uuid::Uuid;

    #[test]
    fn access_denied_is_distinct_and_other_io_payloads_are_redacted() {
        assert_eq!(
            super::connection_error(&io::Error::from_raw_os_error(5)).to_string(),
            "broker access denied"
        );
        assert_eq!(
            super::connection_error(&io::Error::other("SYNTHETIC_PRIVATE_PATH")).to_string(),
            "broker connection failed"
        );
    }

    #[test]
    fn executable_discovery_prefers_sibling_then_absolute_path_and_skips_relative_entries() {
        let root = env::temp_dir().join(format!("teamy-broker-discover-{}", Uuid::new_v4()));
        let sibling_dir = root.join("sibling");
        let path_dir = root.join("on-path");
        fs::create_dir_all(&sibling_dir).unwrap();
        fs::create_dir_all(&path_dir).unwrap();

        let fake_caller = sibling_dir.join("consumer.exe");
        let sibling_broker = sibling_dir.join(super::BROKER_EXECUTABLE_NAME);
        let path_broker = path_dir.join(super::BROKER_EXECUTABLE_NAME);
        fs::write(&path_broker, b"synthetic").unwrap();

        // Missing sibling falls back to absolute PATH directory, skipping relative entries.
        let joined_path = env::join_paths([Path::new("."), path_dir.as_path()]).unwrap();
        assert_eq!(
            super::discover_executable_in(Some(&fake_caller), Some(joined_path.as_os_str()))
                .unwrap(),
            path_broker
        );

        // Sibling takes precedence over PATH when present.
        fs::write(&sibling_broker, b"synthetic").unwrap();
        assert_eq!(
            super::discover_executable_in(Some(&fake_caller), Some(joined_path.as_os_str()))
                .unwrap(),
            sibling_broker
        );

        // Missing everywhere fails with an actionable message without echoing local paths.
        let empty_dir = root.join("empty");
        fs::create_dir_all(&empty_dir).unwrap();
        let err = super::discover_executable_in(
            Some(&empty_dir.join("consumer.exe")),
            Some(empty_dir.as_os_str()),
        )
        .unwrap_err();
        assert!(err.to_string().contains("broker executable not found"));
        assert!(!err.to_string().contains(root.to_string_lossy().as_ref()));

        fs::remove_dir_all(&root).unwrap();
    }
}
