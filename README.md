# teamy-broker

A per-user Windows credential daemon and thin Rust SDK. The broker asks for native approval of an exact item use, reads that field through the existing 1Password CLI desktop integration, and grants a fixed **15-minute hard lease starting at approval**. Activity never renews a lease. There is no secondary one-hour cap.

V1 supports Windows 10/11 desktop sessions and the MSVC Rust toolchain. It is a normal user process, not a Windows service. It requires no elevation. Run `teamy-broker setup` once from an interactive desktop terminal (`WinSta0\Default`) to verify `op.exe` and record per-user readiness; `start`, `serve`, and SDK autostart fail fast with an explicit error if first-time setup has not been completed for the current Windows user or if invoked from a non-interactive/isolated desktop. `start` launches the resident daemon detached in the background (with no console window) and adds a Windows system tray icon with on-demand **Show logs / Hide logs** console replay, lease purge, config folder shortcut, Windows sign-in auto-start toggle (`autostart --enable` / `--disable`), and clean shutdown. `serve` runs the same resident daemon (with system tray by default, or `--no-tray` for headless runs); explicitly configured SDK autostart launches the same binary hidden into the system tray for the current user when running on `WinSta0\Default`. This repository does not install or start a production daemon as part of building or testing.

## Build and commands

```powershell
cargo build --workspace --release
.\target\release\teamy-broker.exe --help
.\target\release\teamy-broker.exe setup
.\target\release\teamy-broker.exe start
.\target\release\teamy-broker.exe autostart --enable
.\target\release\teamy-broker.exe config show
.\target\release\teamy-broker.exe config set --approve-cooldown-seconds 3 --deny-cooldown-seconds 1
.\target\release\teamy-broker.exe config validate
.\target\release\teamy-broker.exe config reset --all
.\target\release\teamy-broker.exe config reset --approve-cooldown
.\target\release\teamy-broker.exe config reset --deny-cooldown
.\target\release\teamy-broker.exe serve --op-executable 'FULL_PATH_TO_OP_EXE'
.\target\release\teamy-broker.exe status
.\target\release\teamy-broker.exe purge --lease-id OPAQUE_UUID
.\target\release\teamy-broker.exe purge --all
.\target\release\teamy-broker.exe stop
```

`status` does not autostart and reports redacted work, approval, cache and cleanup counts plus shutdown safety; see [shutdown status](docs/shutdown-status.md). Purge requires exactly one of `--lease-id` or `--all`. `stop` atomically refuses while work, cached leases or pending cleanup remain. `stop --force` explicitly authorizes cancellation and removal of broker-owned leases; both wait for the endpoint to disappear. `purge --all` also invalidates acquisitions already pending when it begins. Internal `cleanup --lease-id OPAQUE_UUID` is the scheduled task entry point; it accepts no secret, item reference, or path argument.

Configure the official 1Password CLI desktop integration yourself before using real items. The default executable is `op.exe` resolved through PATH; an explicit executable path avoids PATH ambiguity. The broker invokes only `op read --account ACCOUNT --no-newline ITEM_FIELD_REFERENCE`, with stdin closed, stderr discarded, bounded secret output, a two-minute read deadline, and child termination on cancellation. Service-account, Connect and inherited session-token environment variables are removed. It never runs arbitrary caller commands, changes 1Password security settings, signs out, or performs a vault-global lock.

The source follows the command flow: [CLI modules](src/cli/) validate arguments
into [AppRequest](src/broker/app_request.rs), [broker dispatch](src/broker/dispatch.rs)
performs the operation, and [AppResult](src/broker/app_result.rs) returns data to
the CLI's output adapter.

| Source | Ownership |
| --- | --- |
| [src/broker/](src/broker/) | Resident IPC, approvals, fixed leases, provider reads and persistent cleanup. |
| [src/broker/phone/](src/broker/phone/) | Production phone relationships; `config/` owns runtime profiles, `tailnet/` peer admission, and `pairing/` comparison, enrollment and Java worker transport. |
| [src/broker/mobile_dummy/](src/broker/mobile_dummy/) | Synthetic handoff adapters and manual fixtures; never registered by `serve`. |
| [sdk/](sdk/), [src/sdk/](src/sdk/), [src/protocol/](src/protocol/) | Public SDK package, shared client/secret implementation and shared typed wire protocol. The SDK includes only its required Windows helpers. |
| [src/platform/](src/platform/), [android/](android/), [pairing/java/](pairing/java/) | Windows OS adapters, Android lifecycle/UI/Keystore/TLS adapters, and the pinned Java UKEY2 engine with its desktop worker. |
| [handoff/](handoff/) | Pairing bindings shared with resident enrollment, plus the synthetic queue and encrypted transport fixtures. See [mobile ownership](docs/mobile-handoff.md). |

## SDK

This source uses protocol v2. Build the broker and SDK from the same reviewed revision; mixed versions fail closed. During local development, use `{ path = "../teamy-broker/sdk" }`.

Use the separate `teamy-broker-sdk` package. It builds the shared typed protocol, local IPC, protected-cache readers and lease-aware secret handle, without the broker's op adapter, native approval UI, CLI, scheduler, or tracing subscriber.

When using the following Git dependency, select a reviewed revision containing the matching protocol v2 SDK.

```toml
[dependencies]
teamy-broker-sdk = { git = "https://github.com/TeamDman/teamy-broker", package = "teamy-broker-sdk" }
```

```rust,no_run
use teamy_broker_sdk::{AcquireRequest, Backend, Client};
# async fn example() -> eyre::Result<()> {
let client = Client::new(Some(std::path::PathBuf::from("teamy-broker.exe")))?;
let secret = client.acquire(AcquireRequest {
    account: "your-explicit-account".into(),
    secret_ref: "op://YourVault/YourItem/YourField".into(),
    purpose: "Authenticate my application".into(),
    requesting_app: "my-application".into(),
    destination: "https://api.example.invalid".into(),
    backend: Backend::Memory,
}).await?;
secret.expose(|bytes| {
    // Hand bytes directly to the consumer operation. Do not print or log them.
    let _ = bytes;
})?;
client.purge(Some(secret.lease_id.clone())).await?;
# Ok(()) }
```

`Client::new(None)` never starts a daemon. An executable enables bounded, race-safe autostart only when the selected endpoint is absent. Windows launch explicitly disables handle inheritance, so a daemon cannot retain consumer output pipes. An existing incompatible or inaccessible broker is an error; the SDK never silently starts a replacement. The default readiness deadline is 10 seconds; acquisition has a 190-second overall deadline to cover approval and upstream authorization. Control operations can use tighter explicit deadlines through `with_deadlines`.

Consumers must select exactly one explicit provider using `resolve_provider(cli_value, environment_value)`. Both values being set is an error even if equal. Neither set, or an invalid explicit value, is an error. Valid selections are `teamy-broker`, `windows-credential-manager` and `well-known-file`. Match the selected value to the typed backend yourself; there is no discovery or fallback chain. No existing consumers were modified by this repository.

## Storage and cleanup

| Explicit backend | Storage | Cleanup |
|---|---|---|
| `Backend::Memory` | Zeroizing broker memory; default | Broker expiry/purge/shutdown; no scheduled task |
| `Backend::WindowsCredentialManager("teamy-broker/consumer/target")` | Current-user generic credential, bounded envelope | Verified per-lease Task Scheduler entry before publication |
| `Backend::WellKnownFile(absolute_path)` | Current-user DPAPI-protected envelope; atomic same-directory replacement | Verified per-lease Task Scheduler entry before publication |

Persistent locations are consumer-selected. Credential Manager targets require the `teamy-broker/` namespace. File parents must already exist. Existing destinations that do not contain a recognized broker envelope are rejected. File aliases share a canonical-parent lock key; generation IDs ensure an old cleanup cannot remove a replacement. Credential Manager's 2,560-byte blob limit permits at most 2,528 secret bytes; memory and file backends permit 4,096. The file backend uses Windows DPAPI, not custom cryptography.

Persistent publication writes durable opaque-lease metadata, registers and verifies a least-privilege current-user Task Scheduler 2.0 task with `StartWhenAvailable`, then publishes secret bytes. The task command contains only the cleanup verb and an opaque lease UUID. No secrets, item references or destinations are in task arguments. Cleanup locks the destination and deletes only its matching generation. Non-secret lock files are retained to keep the lock identity stable across concurrent processes. Failed cleanup is retained for retry, and broker-visible secret bytes are cleared immediately. Purge reports incomplete cleanup. Persistent backend registration failures prevent a grant.

`load_cached(backend, lease_id)` reads only the selected persistent provider. It validates the live broker lease before and after the read, checks envelope generation and exact expiry, and never autostarts, approves a new item or falls back. The SDK and broker reject expired leases even if the machine was asleep or cleanup was delayed. Broker restart does not resurrect old leases: startup reconciles its old descriptors before serving requests. If reconciliation fails, startup fails closed.

Task Scheduler can run late after resume. Removing or relocating the executable, logging out, disabling Task Scheduler, process crashes, disk failures, and permission changes can delay physical deletion. The scheduler uses three short retries and a long end boundary for missed triggers. Successful SDK validation requires the original live lease; physical bytes remaining on disk are not valid leases. This is not a claim that the OS will delete every copy precisely at 15 minutes.

## Approval and security boundary

On the first timer callback where the production approval dialog is visible,
after checking cancellation and the hard deadline, it requests foreground once
and queues one standard system sound cue. Window creation happens before display
and does not consume this request. If the foreground window does not match the
dialog after the request, it requests one taskbar flash. Later timer callbacks
never repeat focus, flash or sound. Diagnostics record only visibility, the
foreground API return and actual window match, sound queuing and its numeric
failure code, and the prior active state returned by the flash API. Queuing a
sound does not prove it was audible, and Windows can refuse foreground. No system
focus/audio settings or broad foreground permission are changed. The deny
default, timeout and explicit approval requirements remain in force. Rebuilding
does not update a running broker; use its guarded shutdown lifecycle to install
the tested executable when authorized and no requests or cleanup remain active.

`config reset` requires an explicit selection. Use `--all` alone to remove preferences.json, or select one or both of `--approve-cooldown` and `--deny-cooldown`. Selecting both removes the file.

The custom native Win32 approval window shows the exact account, item field reference, purpose, claimed application, connected process ID, destination, storage destination and fixed lease duration with a live 60-second countdown. By default, Approve (and manual credential send) has a 3-second cooldown and Deny has a 1-second cooldown once the window is visible on screen to reduce accidental clicks or stray keystrokes; both cooldowns are per-user preferences (0–59 seconds) stored in `preferences.json` under `AppHome`, configurable via `teamy-broker config set --approve-cooldown-seconds <N> --deny-cooldown-seconds <N>` (or `config show` / `config validate` / `config reset --all`) and read on the next approval or preview dialog without restarting the daemon. Denial is the default; closing, timing out at 60 seconds, disconnecting or cancelling denies. The connected PID comes from the Windows named pipe API. Application names and intent are caller-supplied claims.

This is a **cooperative same-user boundary**, not malware isolation. The named pipe rejects remote clients and has an explicit current-user DACL. A same-user program can spoof the UI, impersonate claims, read or modify that user's state, copy authorized bytes, call op directly, or inspect processes. Administrators and compromised OS components are outside the boundary. UI spoofing risk is explicitly accepted. There is no secure-desktop attestation or binary-signature identity proof.

Only the broker invoking op is a consumer convention. 1Password's own authorization remains account/session based, with 10 minutes idle expiry and a separate 12-hour maximum. Keeping a broker context alive does not make that authorization item-specific. The broker adds an item-specific preflight for each new exact use; cached identical use shares the existing fixed lease. Upstream reauthorization may still be required. See [1Password's authorization model](https://developer.1password.com/docs/cli/app-integration-security#authorization-model).

Purge and stop cannot revoke caller copies, reverse an API call, revoke upstream tokens, or guarantee global vault locking. SDK handles conservatively bound the broker monotonic remainder by local request duration, so transfer delays and wall-clock rollback cannot extend a lease; a handle can expire earlier than the broker lease. Secret handles do not implement reflection/JSON serialization and redact Debug; bytes can be obtained only through an explicit closure after wall-clock and monotonic checks. A caller can intentionally copy them. Zeroization reduces lingering application buffers but cannot guarantee erasure from paging, dumps, OS credential internals or compiler/runtime copies.

## Diagnostics and verification

Stdout contains command results. Private profile values and active pairing comparisons appear only through their explicitly scoped commands. Diagnostics use stderr and optional explicit log files, with independent filters and text/NDJSON encoding inherited from the Teamy CLI template. Producer code never logs secrets, item metadata, raw arguments or arbitrary error/panic payloads. Protocol v2 distinguishes native user denial, approval timeout and upstream credential-read failure using a safe typed enum and static diagnostic messages. See [logging contract](docs/logging-progress.md), [protocol](docs/protocol.md), and [threat model](docs/threat-model.md).

```powershell
cargo +nightly fmt --all -- --check
cargo clippy --workspace --all-targets --all-features --no-deps -- -D warnings
cargo build --examples
cargo test --workspace --features extended_observability
.\check-lint-policy.ps1
cargo run --example synthetic_consumer -- --provider teamy-broker
```

The default tests use fake adapters, injected approvals and storage plus isolated real named pipes. The synthetic autostart helper has a 30-second safety deadline and is stopped by the test. It never invokes op or writes real credentials. Native OS backend tests are ignored by default; only run them after reviewing the isolated synthetic writes and temporary task registration:

```powershell
cargo test --test native_backend -- --ignored --test-threads=1
```

Those tests use random `teamy-broker/synthetic-test/` targets, temporary DPAPI files and exact opaque task IDs, and verify their removal. No real vault reads, real approval acceptance, OAuth grants, security-setting changes or live API calls are part of validation. Native UI and actual 1Password authorization require separate human testing; synthetic tests do not claim to verify those live flows.

MPL-2.0. Started from the verified Teamy Rust CLI source snapshot based on `99460d927c745a43285b0c5206fc2d42cec33ebc`; changes are confined to this new repository.


## Phone approvals and pairing

Explicit phone enrollment supports shared previews over authenticated Tailscale connections. Human UKEY2 comparison precedes certificate enrollment; scoped CLI inspection, confirmation and cancellation address one exact pairing attempt. Enrollment grants no credential access: each exact credential action needs a separate one-use authorization. Android uses Keystore and a user-started foreground service with Stop. See [phone approvals](docs/phone-approvals.md) for dependencies, pairing controls, revocation, fixture restrictions and recovery limits. Building does not arm pairing or create trust.

`teamy-broker phone wizard` provides a guided inline Ratatui setup, pairing, and hardware co-signer registration workflow on `stderr` (with `--no-ui` plain fallback). `teamy-broker phone configure --help` exposes runtime peer and Java settings. Configure while the daemon is stopped; an enrolled relationship must be explicitly revoked (`teamy-broker phone revoke`) before changing its settings. `teamy-broker phone config show` reports redacted readiness (add `--connection-string` to emit the non-secret copyable `teamy-broker-connect://v1?...` URI for Android, or `--show-values` for full fields), and `teamy-broker phone config validate` checks the local configuration without network or trust changes. Phone-capable distribution uses `package-broker.ps1` to place the verified Java runtime beside the executable, so a moved installation does not require the source checkout.
