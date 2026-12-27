# Signed Unattended Updates & Teamy Code Signing Plan

**Status:** Active
**Primary root:** `teamy-broker` (`main`; cross-repo plan spanning `teamy-broker`, `teamy-mft`, and all Teamy desktop apps)
**Last updated:** 2026-12-27

## Status markers
- `[ ]` Not started
- `[~]` In progress
- `[x]` Complete
- `[!]` Blocked (include exact blocker, last evidence, and unblock condition)

---

## 1. Purpose and scope

Establish a clean, self-sovereign code-signing and unattended-update architecture across the Teamy Windows ecosystem so that:

1. **Unattended `teamy-mft-daemon` updates work without UAC when the operator only has their phone** — instead of giving `teamy-broker` arbitrary elevated command execution, the already-elevated `teamy-mft-daemon` (`LocalSystem`) verifies cryptographic signatures and anti-rollback metadata on a locked private staging copy before replacing itself atomically via same-volume `MoveFileExW` and restarting cleanly.
2. **Human authorization stays stratified and practical** — `teamy-broker` models distinct sensitivity tiers so routine API keys, user-space app signing, and privileged service updates carry appropriate friction, defaults, and bounded time-boxed iteration grants (for example, a human-authorized 10–30 minute coding-agent fix/deploy loop).
3. **All Teamy desktop executables and shared PowerShell scripts can be Authenticode-signed** from a single offline `Teamy Personal Root CA` backed up in 1Password.
4. **Standalone / work-computer builds stay 100% frictionless** — `teamy-mft` continues to build from source and run cleanly without any Windows service installed, without `teamy-broker`, without 1Password, and without signing keys.

### Participating repositories
- **Coordination, policy, 1Password integration, and phone MFA:** `teamy-broker` (host + Android app)
- **Privileged service self-update target:** `teamy-mft`
- **User-space apps and script signing consumers:** `teamy-mover`, `teamy-git`, `teamy-transcriber`, `teamy-zerogrep`, `teamy-instagram`, `teamy-downloader`, `Cloud-Terrastodon`

### Explicit non-goals
- Never turn `teamy-broker` into an arbitrary elevated command proxy or generic shell executor (preserves `docs/threat-model.md`).
- Never require Microsoft EV / VBS Enclave signing certificates or global Windows Test-Signing mode.
- Never force `LocalMachine` PowerShell `ExecutionPolicy` to `AllSigned` on development workstations.
- Never require a Windows service, `teamy-broker`, or code-signing infrastructure to build or run `teamy-mft` on a work computer.
- Never store raw private keys, passphrases, or PFX files in Git repositories, unencrypted config files, or logs.

---

## 2. Confirmed decisions and constraints

1. **1Password as key vault and human barrier:** Signing keys and the offline Root CA live in 1Password. On desktop, 1Password Desktop + Windows Hello + CLI app integration provide the human unlock barrier; away from desktop, `teamy-broker`'s mutual-TLS 1.3 phone channel provides out-of-band MFA approval.
2. **Stratified sensitivity tiers (not blanket bans on remembered grants):**
   - **Standard secrets (`standard-secret`):** Routine API keys (e.g., SubDL, YouTube Data API). Defaults to `15m (once)`, allows remembered consent up to the user's configured cap (up to `7d`).
   - **App & script signing (`app-code-signing`, Tier 2):** Signs user-space Teamy executables and `.ps1` scripts using the `Teamy App & Script Signing` leaf certificate. Supports bounded session grants (e.g., `15m`–`4h`) for smooth build iteration. **Never** trusted by `teamy-mft-daemon` for self-updates.
   - **Privileged service update signing (`privileged-service-update`, Tier 1):** Signs `teamy-mft-daemon` (and any future elevated service) using the dedicated `Teamy Service Update Signing` leaf certificate (and optional phone Android Keystore co-signature). Defaults to **exact single-use per build SHA-256**, while explicitly allowing a short, high-visibility, time-boxed iteration window (e.g., `10m` or `30m`) scoped to a specific target service when the operator deliberately authorizes an unattended agent deploy/test loop. Must be one-tap revocable from desktop tray or phone.
   - **Broker-internal signing boundary:** Signing operations execute inside `teamy-broker` (caller submits artifact path, expected SHA-256, tier, and purpose; `teamy-broker` fetches the ephemeral PFX/passphrase from 1Password, runs `signtool.exe` / Authenticode signing, verifies the resulting signature, and wipes ephemeral key material). Raw private key bytes never cross the IPC pipe to calling scripts or coding agents, avoiding both key exfiltration during bounded iteration grants and the 4,096-byte secret-frame limit.
3. **Phone-as-MFA + UAC break-glass recovery:** Losing or replacing the phone never bricks the desktop. Local Windows Administrator + UAC (`teamy-mft service upgrade` and `teamy-broker phone revoke`) remains the authoritative local recovery path.
4. **Work-computer non-daemon portability (non-negotiable):**
   - `teamy-mft` is built from source and used on work computers without installing the `teamy-mft-daemon` service.
   - On those machines, `teamy-mft sync` intentionally triggers a UAC prompt every time (protecting raw NTFS MFT data, which can contain resident file contents), while unprivileged `teamy-mft query` reads the published search index.
   - Signing in `install.ps1` / `update.ps1` must remain strictly opt-in (or auto-skipped cleanly when no signing profile is configured) so plain `cargo install --path .` and unsigned source builds continue working identically everywhere.
5. **PowerShell `ExecutionPolicy`:** Keep `LocalMachine = RemoteSigned` on developer machines. Sign released/shared `.ps1` scripts via `Set-AuthenticodeSignature` so they pass verification under Mark of the Web (`:Zone.Identifier`) and `Get-AuthenticodeSignature` audits without blocking local script edits.
6. **Same-volume two-step `MoveFileExW` replacement and v2 cleanup:** `teamy-mft-daemon` stages and verifies updates inside `%ProgramData%\teamy_mft\bin\` (protected `SY`/`BA` DACL, no reparse points), then performs a two-step same-volume rename (`teamy-mft.exe` -> `teamy-mft.exe.prev`, then `staged.exe` -> `teamy-mft.exe`) before stopping cleanly so the unprivileged owner can restart it via existing `SERVICE_START` (`RPLOLC`) rights without UAC. Because Windows blocks deleting an active image (`MmFlushImageSection(MmFlushForDelete)`), v1 cannot delete `teamy-mft.exe.prev` while running; v2 removes `teamy-mft.exe.prev` after healthy startup (which also preserves a rollback image if v2 fails to boot). *(Note: `MoveFileWithProgressW` / `CopyFileExW` progress callbacks are separately noted as a UX enhancement for `teamy-mover` copy dialogs and byte-rate/ETA logging.)*
7. **Interactive 1Password writes today; preflighted secret-upsert in `teamy-broker` later:** For today's rare one-time Root CA / leaf cert bootstrap, storing new items via `op` with the operator present for Windows Hello is appropriate. Longer term, `teamy-broker` should add a preflighted secret write/upsert operation showing the exact target reference and whether it creates a new entry or overwrites an existing one so future API-key provisioning never habituates the operator to opaque raw Windows Hello prompts.
8. **Publication hygiene:** All plans, docs, scripts, and tests in `teamy-broker` must pass `./check-publication.ps1` (no local drive paths, no non-synthetic `op://` references, no real tailnet IPs or device names).

---

## 3. Key technical references

- **Win32 self-update & file locking:**
  - `MoveFileExW`: https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-movefileexw
  - `CreateFileW` (`FILE_SHARE_DELETE`): https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-createfilew
  - `MmFlushImageSection`: https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/ntifs/nf-ntifs-mmflushimagesection
  - `FILE_RENAME_INFO`: https://learn.microsoft.com/en-us/windows/win32/api/winbase/ns-winbase-file_rename_info
- **Windows verification & cryptography:**
  - `WinVerifyTrust`: https://learn.microsoft.com/en-us/windows/win32/wintrust/nf-wintrust-winverifytrust
  - CNG Key Storage Providers (`MS_PLATFORM_CRYPTO_PROVIDER`): https://learn.microsoft.com/en-us/windows/win32/seccng/cng-key-storage-providers
  - VBS Enclaves (evaluated and ruled out for personal self-signed tooling due to Microsoft enclave signing requirement): https://learn.microsoft.com/en-us/windows/win32/secprov/virtualization-based-security-vbs-enclaves
- **1Password security architecture:**
  - Security Design White Paper: https://agilebits.github.io/security-design/
  - Windows Hello unlock: https://support.1password.com/windows-hello/
  - CLI App Integration: https://developer.1password.com/docs/cli/app-integration/
- **Repository anchors:**
  - `teamy-broker`: `docs/threat-model.md`, `docs/protocol.md`, `docs/phone-approvals.md`, `src/broker/grants/`, `src/broker/preferences/`, `src/broker/phone/`, `android/build-release.ps1`
  - `teamy-mft`: `src/machine/service.rs`, `src/machine/security.rs`, `src/machine/config.rs`, `src/machine/ipc.rs`, `src/cli/command/service/upgrade/service_upgrade_cli.rs`, `install.ps1`

---

## 4. Open decisions (confirm before implementing affected phase)

- **Phase 1 — Key algorithm & validity:** Default recommendation is **ECDSA P-384** (or RSA-4096 if broad legacy tool compatibility is preferred) for the 10-year offline `Teamy Personal Root CA`, and **ECDSA P-256 / RSA-3072** (3-year) for the Tier 1 and Tier 2 Authenticode leaf certificates with RFC 3161 timestamping (optional offline fallback when offline). Reversible at bootstrap time.
- **Phase 2 vs Phase 4 ordering:** Confirm whether Phase 3 (`teamy-mft` signed self-update) should ship first with **Tier 1 Authenticode + signed update manifest via 1Password/`teamy-broker`**, then add **Phase 4 phone Android Keystore co-signing** as an additive second factor, OR require phone Android Keystore co-signing from day one. (Plan is structured so Phase 3 supports an optional co-signer public key in `machine_config.json`, allowing immediate desktop bootstrap and seamless Phase 4 upgrade.)

---

## 5. Phases and work items

### Phase 1 — Personal PKI & 1Password Key Bootstrap (Desktop-Present, One-Time)

#### [x] 1.1 Define certificate hierarchy and 1Password item layout
**Completion notes (2026-12-26):**
- Generated in memory via `.NET CertificateRequest` (zero private keys written to disk or CLI args; piped via stdin JSON into 1Password):
  - Offline Root CA: `CN=Teamy Personal Root CA, O=TeamDman` (ECDSA P-384, SHA-256 `F43DE843B7A0CF15AC4358072C3F4FE752199647E37D83B794887F67D24EB6B4`, SHA-1 `880B7015FB9FF4D227DB9C54675786E90B1F865B`, valid to `2036-12-27`).
  - Tier 1 Leaf (`privileged-service-update`): `CN=Teamy Service Update Signing, O=TeamDman` (ECDSA P-256, EKU `1.3.6.1.5.5.7.3.3`, SHA-256 `B675CBD90670F090E61521631BEB8232123CDEC6F08BF3607B48AE191313616D`, SHA-1 `7F0DEC12F98D9DBDBA5F41FB47C0FAC4F4C83941`, valid to `2029-12-27`).
  - Tier 2 Leaf (`app-code-signing`): `CN=Teamy App & Script Signing, O=TeamDman` (ECDSA P-256, EKU `1.3.6.1.5.5.7.3.3`, SHA-256 `620A678300E51753535969B0AF6FEF464D04F309D8E816624CCEBDF93BCFA6B3`, SHA-1 `845BBC048797BC3ECF825A3AE616F87F489AA059`, valid to `2029-12-27`).
- Exported public `.cer` files and non-secret `public-certs.json` into `%LOCALAPPDATA%\TeamDman\teamy-pki\`.

**Work:**
- Document and script (non-destructive, explicit opt-in) creation of:
  - Offline `Teamy Personal Root CA` (stored only in 1Password; never left on disk after issuing leaf certs).
  - Tier 1 leaf cert: `Teamy Service Update Signing` (EKU `1.3.6.1.5.5.7.3.3` Code Signing), stored as a dedicated PFX + passphrase in 1Password (e.g., `op://YourVault/Teamy-Service-Update-Signing/...`).
  - Tier 2 leaf cert: `Teamy App & Script Signing` (EKU `1.3.6.1.5.5.7.3.3` Code Signing), stored as a separate PFX + passphrase in 1Password (e.g., `op://YourVault/Teamy-App-Signing/...`).
- Record public certificates and SHA-256 thumbprints (non-secret) for pinning.

**Validation:**
```pwsh
# Verify both leaf certs chain cleanly to Root CA and carry Code Signing EKU without leaving raw PFX files in repo directories.
Get-AuthenticodeSignature <temp-signed-probe.exe> | Format-List Status, SignerCertificate
```

**Completion criteria:** Root CA + Tier 1 + Tier 2 certificates exist in 1Password, public thumbprints are recorded, and no private key material remains on disk outside ephemeral signing buffers.

#### [x] 1.2 One-time elevated trust-store bootstrap on primary desktop
**Completion notes (2026-12-26):**
- Imported public `.cer` files elevated via `Import-Certificate`: Root CA into `LocalMachine\Root`, Tier 1 and Tier 2 leaf certs into `LocalMachine\TrustedPublisher`.
- Confirmed `Get-ExecutionPolicy -List` remains `LocalMachine = RemoteSigned`.

**Work:**
- Install public `Teamy Personal Root CA` certificate into `LocalMachine\Root`.
- Install public Tier 1 and Tier 2 leaf certificates into `LocalMachine\TrustedPublisher` (prevents interactive publisher prompts for signed `.ps1` scripts).
- Confirm `Get-AuthenticodeSignature` returns `Status = Valid` on a test-signed binary and `.ps1` script without altering `LocalMachine` `ExecutionPolicy` (`RemoteSigned`).

**Validation:**
```pwsh
Get-ExecutionPolicy -List
Get-AuthenticodeSignature <temp-signed-probe.exe>
Get-AuthenticodeSignature <temp-signed-probe.ps1>
```

**Completion criteria:** Windows validates both Tier 1 and Tier 2 signatures offline with `Status = Valid` while `LocalMachine` stays `RemoteSigned`.

---

### Phase 2 — `teamy-broker` Stratified Sensitivity Tiers & Scoped Signing Support

#### [x] 2.1 Add stratified sensitivity tiers to `teamy-broker` policy and preferences
**Completion notes (2026-12-27):**
- Added `SensitivityTier` (`standard-secret`, `app-code-signing`, `privileged-service-update`) under `src/protocol/sensitivity_tier.rs`, surfaced optionally on `CredentialContext`, `RememberedGrantSummary`, and `RememberedGrantDetail` without breaking existing protocol v2 peers.
- Extended `ApprovalDuration` with `TenMinutes` (`10m`) and `ThirtyMinutes` (`30m`), plus tier-aware `available_for_tier`, `validate_for_tier`, `pill_label_for_tier`, and `subtitle_for_tier` enforcing per-tier closed preset sets and hard caps server-side (`7d` standard, `4h` Tier 2, `30m` Tier 1).
- Extended `UserPreferences` (`preferences.json` v1, backward-compatible with older v1 files) and `teamy-broker config set/reset` with `max_app_signing_grant_duration_seconds` (default/max `14400`) and `max_service_update_grant_duration_seconds` (default/max `1800`).
- Added tier-distinct native approval dialog modes (`AppSigning`, `ServiceUpdateSigning`), badges, and bounded duration pills, plus immediate revocation via `grants revoke` and `Engine::acquire` fail-closed rejection of `sign:*` scopes.

**Work:**
- Introduce a validated `SensitivityTier` domain enum (`StandardSecret`, `AppCodeSigning`, `PrivilegedServiceUpdate`) in `teamy-broker`.
- Associate per-tier default and maximum grant durations in `UserPreferences` (e.g., `StandardSecret` up to `7d`, `AppCodeSigning` up to `4h`, `PrivilegedServiceUpdate` default `Once` with explicit high-friction bounded iteration presets such as `10m` / `30m`).
- Surface the tier clearly in native desktop approval dialogs, system tray grant listings, and phone approval payloads (backward-compatible capability negotiation in `docs/protocol.md`).
- Ensure `grants revoke` (CLI, tray, and phone) immediately retires any active Tier 1 / Tier 2 iteration window.

**Validation:**
```pwsh
./check-all.ps1
./check-publication.ps1
```

**Completion criteria:** Unit and IPC contract tests prove per-tier ceilings are enforced server-side, Tier 1 defaults to single-use `Once`, explicit `10m`/`30m` Tier 1 windows expire and revoke fail-closed, and all existing `teamy-broker` tests pass.

#### [x] 2.2 Add a narrow broker-internal `sign-artifact` operation using `signtool.exe`
**Completion notes (2026-12-27):**
- Added capability `sign-artifact-v1`, protocol records `SignArtifactRequest` and `SignArtifactResult`, `Client::sign_artifact`, `sign_session`, and `Engine::sign_artifact` keeping raw `.pfx` bytes strictly inside `teamy-broker`.
- Implemented injectable `ArtifactSigner` plus production `SignToolArtifactSigner` under `src/broker/signing/`: reparse-point path rejection, pre-sign SHA-256 verification, strict RFC 4648 base64 decoding (bounded to 16 KiB in `Zeroizing<Vec<u8>>`), user-private DACL (`D:P(A;;FA;;;{sid})`) temp PFX staging shredded on `Drop`, Windows Kits / PATH `signtool.exe` discovery, direct `CREATE_NO_WINDOW` invocation, and native Win32 `CryptQueryObject` signer certificate thumbprint/subject extraction (zero PowerShell subprocess).
- Single-use `Once` signing never caches key material or persists grants; explicit bounded signing iteration windows (`10m`/`30m` Tier 1, `30m`/`1h`/`4h` Tier 2) persist only non-secret consent metadata in `grants-v1.dpapi` and clear RAM signing material on expiry, `purge`, `grants revoke`, or restart.
- Added `teamy-broker signing-profile` (`show`/`set`/`clear` on non-secret `AppHome\signing-profile.json`) and `teamy-broker sign` CLI (with Tier 1 `SignedUpdateManifest` atomic output via `--manifest-out`).
- Verified offline with synthetic `FakeArtifactSigner` integration contracts (`tests/signing_contract.rs`), `cargo clippy --offline --workspace --all-targets --no-deps -- -D warnings`, `cargo test --offline --workspace`, and `./check-publication.ps1`.

**Work:**
- Add a capability-gated `sign-artifact` IPC operation and CLI subcommand (`teamy-broker sign ...`) where signing executes **inside `teamy-broker`** (raw private key bytes never cross the IPC pipe to the caller):
  - Caller submits `{ artifact_path, expected_sha256, tier, target_app, purpose, manifest_metadata }` (validated at the boundary; rejects relative paths, reparse points, and mismatched SHA-256).
  - Approval dialog / phone preview displays the tier badge, target app/service, version/git rev, and exact `expected_sha256` (using the tier's default `Once` or explicit bounded iteration grant).
  - On approval, `teamy-broker` reads the tier's PFX/passphrase from 1Password, verifies the file SHA-256 again on an opened handle/locked copy, invokes Windows SDK `signtool.exe` (SHA-256 digest, optional RFC 3161 timestamp), verifies `WinVerifyTrust` / `Get-AuthenticodeSignature`, immediately shreds/clears ephemeral PFX buffers, and returns `{ signed: true, signer_thumbprint, signed_sha256 }` (plus `update-manifest.json` for Tier 1).
- Keep `teamy-broker` strictly unprivileged and never allow arbitrary command execution.

#### [ ] 2.3 Future follow-up: Preflighted secret write/upsert in `teamy-broker`
**Work (tracked for after Phase 3–5 rollout):**
- Add a preflighted `secret-store` / `secret-upsert` operation so future API key provisioning routes through `teamy-broker`'s explicit approval UI (clearly showing target vault/item/field and whether it creates a new entry or overwrites an existing one) instead of habituating the operator to opaque raw Windows Hello CLI prompts.

**Validation:**
```pwsh
# Synthetic self-signed test cert in an isolated temp directory (no real 1Password read required for CI/offline tests)
cargo test --offline --workspace
```

**Completion criteria:** Automated tests verify signing + temp-secret cleanup + fail-closed behavior on denied/timed-out broker approvals.

---

### Phase 3 — `teamy-mft` Signed Self-Update Verifier & TOCTOU-Safe Swap

#### [x] 3.1 Implement pinned Authenticode + manifest verification in `teamy-mft`
**Completion notes (2026-12-27):**
- Implemented in `teamy-mft` commit `b1fa3b7`: enabled `Win32_Security_WinTrust` and `Win32_Security_Cryptography*` on the existing `windows` crate (zero new third-party crates).
- Added one-type-per-file modules under `src/machine/update/`: `SignedUpdatePolicy` (optional in `machine_config.json`, absent on standalone/work installs), `SignedUpdateManifest` (Facet JSON v1 matching `teamy-broker`), `AppliedUpdateState`, `UpdateStateStore` (strictly monotonic `last_update_sequence` and `last_build_unix_ms`), CNG `sha256` + constant-time hex comparison, `AuthenticodeVerifier` (`WinVerifyTrust` + `CERT_FIND_EXT_ONLY_ENHKEY_USAGE_FLAG` + CNG DER SHA-256 cross-check against pinned thumbprint), and Phase 4 ECDSA P-256 `phone_cosignature` verifier (`BCryptVerifySignature`).
- Verified offline with `cargo fmt --check`, `cargo clippy --offline --locked --all-targets -- -D warnings`, and `cargo test --offline --locked` (covering valid pinned signature, unpinned cert rejection, tampered bytes, downgrade/replay rejection, wrong `target_service`, and optional phone co-signature fail-closed enforcement).
**Work:**
- Add `Win32_Security_WinTrust` and `Win32_Security_Cryptography` features to `teamy-mft`'s existing `windows` dependency (no new third-party crates).
- Implement dedicated one-type-per-file verification modules under `src/machine/update/`:
  - `SignedUpdatePolicy` (stored in admin-owned `machine_config.json`, optional — absent on work computers / legacy installs): pinned Tier 1 certificate SHA-256 thumbprint, required EKU `1.3.6.1.5.5.7.3.3`, optional Phase 4 phone co-signer ECDSA P-256 public key.
  - `SignedUpdateManifest` (Facet JSON v1): `schema_version`, `target_service`, `app_version`, `git_revision`, `build_unix_ms`, `update_sequence`, `exe_sha256`.
  - `UpdateStateStore` (`%ProgramData%\teamy_mft\update_state.json`, `SY`/`BA` protected DACL): persists strictly monotonic `last_update_sequence` and `last_build_unix_ms` to defeat downgrade/replay attacks.
  - `AuthenticodeVerifier`: runs `WinVerifyTrust` (`WINTRUST_ACTION_GENERIC_VERIFY_V2`, `WTD_REVOCATION_CHECK_NONE` for offline private CA) **and** extracts the signer cert via `WTHelperProvDataFromStateData` / `CryptQueryObject` to assert exact pinned thumbprint + Code Signing EKU.

**Validation:**
```pwsh
cargo clippy --offline --all-targets --no-deps -- -D warnings
cargo test --offline
```

**Completion criteria:** Offline tests verify: (a) valid pinned cert + fresh manifest passes, (b) valid signature from an *unpinned* cert (e.g., Tier 2 or arbitrary Microsoft binary) is rejected, (c) tampered bytes after signing are rejected, (d) replayed older `update_sequence` / `build_unix_ms` is rejected, (e) wrong `target_service` is rejected.

#### [x] 3.2 Implement TOCTOU-safe private staging, 2-step `MoveFileExW` swap, and `apply_signed_update` RPC
**Completion notes (2026-12-27):**
- Implemented in `teamy-mft` commits `b1fa3b7` and `76d3e8d`: bumped `DAEMON_RPC_COMPAT_VERSION` to `16`, added owner-pipe RPC `apply_signed_update`, and implemented `apply_signed_update` / `replace_running_binary` / `cleanup_previous_service_binary` in `src/machine/update/apply_signed_update.rs`.
- Staging copies candidate bytes first into a private `SY`/`BA`-protected temp file inside `%ProgramData%\teamy_mft\bin\`, rejects reparse points and `target/{debug,release}` dev paths, verifies SHA-256 + Authenticode + pin + monotonic state strictly on the private copy, hardens ACLs, performs same-directory two-step `MoveFileExW` (`teamy-mft.exe` -> `teamy-mft.exe.prev`, then staged -> `teamy-mft.exe`), persists monotonic state, and transitions cleanly to `SERVICE_STOP_PENDING` -> `SERVICE_STOPPED`.
- Commit `76d3e8d` added distinct `WindowsServiceState::StopPending` handling in `src/machine/service.rs` after live end-to-end testing revealed `query_service_state` previously collapsed `SERVICE_STOP_PENDING` into `Stopped` (causing `wait_for_stopped` to return early and race `StartServiceW`); added unit tests proving `wait_for_stopped` polls cleanly through `StopPending` until `Stopped`.
- Added `--signed`, `--manifest`, `--candidate`, `--pin-signer-sha256`, and `--clear-pinned-signer` to `teamy-mft service upgrade` while keeping elevated `teamy-mft service upgrade` as the desktop bootstrap and break-glass recovery path.
- Verified with live running-process `MoveFileExW` unit test (449+ tests passing) and daemon-free CLI tests.
**Work:**
- Add an owner-pipe RPC `apply_signed_update(candidate_path, manifest, optional_cosig)` to `teamy-mft`'s daemon IPC (`src/machine/ipc.rs`, `src/machine/daemon.rs`, bump `DAEMON_RPC_COMPAT_VERSION`).
- Inside `LocalSystem` daemon:
  1. Reject immediately if `SignedUpdatePolicy` is not configured in `machine_config.json` (fail closed).
  2. Check `verify_no_reparse_point_in_path` on `%ProgramData%\teamy_mft\bin` and open `candidate_path` rejecting reparse points.
  3. Copy candidate bytes into a private `D:P(A;;FA;;;SY)(A;;FA;;;BA)` temp file inside `%ProgramData%\teamy_mft\bin\` (same NTFS volume, unwritable by unprivileged user).
  4. Run full `AuthenticodeVerifier` + SHA-256 + monotonic anti-rollback + optional co-signature verification **strictly on the locked private copy**.
  5. Apply `restrict_service_binary_path` ACL to the verified staged file.
  6. Perform two-step same-directory `MoveFileExW`: remove stale `teamy-mft.exe.prev` -> rename running `teamy-mft.exe` to `teamy-mft.exe.prev` -> rename verified staged file to `teamy-mft.exe`.
  7. Persist updated monotonic state, return `Ok(UpdateStagedRestartRequired)` to the client, and cleanly transition the service to `SERVICE_STOPPED`.
- On healthy startup, the new daemon cleans up `teamy-mft.exe.prev`.
- Add `teamy-mft service upgrade --signed` (unprivileged path) that calls `apply_signed_update`, waits for `Stopped`, calls existing unprivileged `start_service_if_needed`, and asserts `ping` matches the new `git_revision` + `build_unix_ms`.
- Keep existing elevated `teamy-mft service upgrade` intact as the desktop bootstrap and break-glass recovery path.

**Validation:**
```pwsh
# Unit/integration test simulating 2-step MoveFileExW on a locked/running helper binary + daemon-free CLI tests
cargo test --offline
```

**Completion criteria:** Automated tests prove the two-step swap succeeds while a child process is actively running the old `.exe`, rejects cross-volume/reparse-point attacks, and preserves daemon-free `teamy-mft sync` / `query` behavior with zero signing config.

#### [x] 3.3 Update `teamy-mft/install.ps1` with opt-in signing and work-computer preservation
**Completion notes (2026-12-27):**
- Implemented in `teamy-mft` commits `b1fa3b7` and `6fa3ce3`: added strictly opt-in `-Sign` (Tier 2 CLI signing) and `-SignedUpgradeService` (Tier 1 service signing + unprivileged `service upgrade --signed`) to `install.ps1` while preserving plain `./install.ps1` and unsigned work-computer source builds with zero signing dependencies.
- Completed one-time elevated desktop bootstrap (`teamy-mft service upgrade --pin-signer-sha256 <TIER1_SHA256>`) on commit `6fa3ce3`.
- Verified live end-to-end zero-UAC self-update via `./install.ps1 -SignedUpgradeService` upgrading the running `LocalSystem` daemon from `6fa3ce3` (`build_unix_ms=1798349187408`) to `76d3e8d` (`build_unix_ms=1798350682411`) in ~1.1 s with exit code `0`, zero UAC prompts, `Get-AuthenticodeSignature` `Status = Valid` (`CN=Teamy Service Update Signing, O=TeamDman`), `teamy-mft.exe.prev` automatically removed after v2 healthy startup, and `teamy-mft service status` reporting `machine-daemon-build-fully-matching=true`.
**Work:**
- Add optional `-Sign` / `-SignedServiceUpgrade` parameters (or detect an explicit local opt-in config) to `install.ps1`.
- Ensure plain `./install.ps1` and `cargo install --path .` on a work computer with no daemon and no signing config continue working with zero warnings or failures.
- Run one elevated `teamy-mft service upgrade --pin-signer-thumbprint <TIER1_SHA256>` on the primary desktop to complete the bootstrap.

**Validation:**
```pwsh
# Primary desktop end-to-end smoke test (after one-time elevated bootstrap):
# Build a fresh revision, sign via Tier 1, run unprivileged upgrade, confirm zero UAC prompt and matching daemon build hash.
teamy-mft service status
```

**Completion criteria:** Subsequent `teamy-mft` daemon upgrades succeed from an unprivileged shell after Tier 1 approval, with zero UAC prompts, while elevated `teamy-mft service upgrade` still works as break-glass recovery and work-PC unsigned installs remain unaffected.

---

### Phase 4 — Phone Hardware Co-Signing (Android Keystore MFA Upgrade)

#### [~] 4.1 Add non-exportable Android Keystore manifest signing to `teamy-broker`
**Completion notes (2026-12-27 — code & offline verification complete; live release APK + device pin pending):**
- Implemented in `teamy-broker` commit `c8cd87a` (zero new crates, zero `Cargo.lock` changes) and `teamy-mft` commit `6ea1011` (zero new crates, zero `Cargo.lock` changes):
  - **Android Keystore (`teamy-broker`):** Added isolated `CosignerKeyPolicy.java` (`teamy-update-cosigner-p256-v1`, `SHA-256` only, rejects `"NONE"`), `UpdateManifestPayload.java` (byte-for-byte canonical payload parity with Rust verified by shared golden SHA-256 `d297da2ca2bb534ac08f3826ad3e9377a5d7d14dc7cf142fff36a18bd0f6efc6`), `PhoneCosigner.java` (`AndroidKeyStore` ECDSA P-256 with `setUnlockedDeviceRequired(true)` on API >= 28, `isInsideSecureHardware()` check, `SHA256withECDSA` self-test, cleared on `PhoneIdentity.forget`), `PhoneConnection` `register-cosigner` / `cosign` operations (keeping exact 6-field `Reply`), `PhoneService` auto-registration + `"update-cosign-v1"` validation (gated by `CredentialReleaseIdentity` release policy), and `BrokerActivity` **SERVICE UPDATE CO-SIGN (HARDWARE KEY)** UI + co-signer SPKI fingerprint/copy controls.
  - **Desktop `teamy-broker`:** Added Windows CNG ECDSA P-256 verifier (`p256_cosignature.rs` + `owned_bcrypt_key.rs`), DPAPI-stored `phone_cosigner_spki_b64` in `phone::store::Record` (idempotent registration, rejects silent replacement, cleared on `phone revoke`), `CosignHub` / `PendingCosign` / `CosignOutcome`, capability `phone-cosign-v1`, IPC ops `phone-cosigner-export` & `phone-cosign-manifest`, SDK methods, `teamy-broker phone cosigner export` & `teamy-broker phone cosigner sign` CLIs, `teamy-broker phone wizard`, and `teamy-broker sign --phone-cosign [--cosignature-out <PATH>]`.
  - **`teamy-mft`:** Added `p256_spki_sha256_hex`, elevated `service upgrade --pin-phone-cosigner-spki <SPKI_B64>` and break-glass `--clear-phone-cosigner`, unprivileged `--signed --phone-cosignature` / `--phone-cosignature-file`, `service status` co-signer pin + SHA-256 fingerprint reporting, and opt-in `-PhoneCosign` / `-PhoneCosignaturePath` in `install.ps1`.
- **Offline verification:** `teamy-broker` `.\check-all.ps1` passed (exit 0; 371 Rust tests, 58 Java pairing tests, all Android host checks + `android-35` `javac` dry-run, `.\check-publication.ps1` passed across 561 files); `teamy-mft` `fmt`, `clippy --all-targets -- -D warnings`, and 458 tests passed.
- **Remaining live operator steps to mark `[x]`:** Build and install the signed private release Android APK (`android/build-release.ps1`), connect phone via `teamy-broker phone wizard` to pair and register its hardware co-signer SPKI, verify `teamy-broker phone cosigner export` fingerprint against the phone screen, run elevated `teamy-mft service upgrade --pin-phone-cosigner-spki <SPKI_B64>`, and run a live `./install.ps1 -SignedUpgradeService -PhoneCosign`.
**Work:**
- Generate a dedicated non-exportable ECDSA P-256 key in Android Keystore inside the `teamy-broker` Android app (bound to device unlock/biometric auth where available, separate from the mutual-TLS transport key).
- Extend the mutual-TLS 1.3 phone protocol (`docs/phone-approvals.md`) with a capability-gated `sign-update-manifest` request displaying `target_service`, `app_version`, `git_revision`, `exe_sha256`, and `update_sequence` (plus optional bounded session mode when explicitly authorized).
- Export the phone's public key on desktop so `teamy-mft` can pin it in `machine_config.json` (elevated once during enrollment, re-pinned via UAC if the phone is ever replaced).
- Verify the ECDSA P-256 co-signature inside `teamy-mft-daemon` via Windows CNG `BCryptVerifySignature` alongside the Tier 1 Authenticode check.

**Validation:**
```pwsh
./pairing/java/build.ps1 -Test
./android/check-java.ps1
./check-all.ps1
./check-publication.ps1
```

**Completion criteria:** `teamy-mft-daemon` rejects an Authenticode-only candidate when phone co-signing is pinned, accepts when both Tier 1 Authenticode and the enrolled phone's hardware ECDSA signature verify, and cleanly re-pins via local UAC if the phone is replaced.

---

### Phase 5 — Fleet-Wide App & Script Signing Rollout

#### [~] 5.1 Wire optional Tier 2 signing into Teamy desktop apps and shared scripts
**Completion notes (2026-12-27 — 8 of 9 repos wired & verified; `Cloud-Terrastodon` deferred and live desktop rollout ready):**
- Added strictly opt-in Tier 2 (`app-code-signing`) signing hooks while preserving 100% unsigned standalone / work-computer builds (default off; fail-fast when `-Sign` or `-SignScripts` is requested without `teamy-broker` on `PATH`):
  - `teamy-broker` (`c8cd87a`): `package-broker.ps1` (`-Sign`, signs packaged binary before recording `package-manifest.json` hashes)
  - `teamy-mft` (`b1fa3b7`, `6fa3ce3`, `6ea1011`): `install.ps1` (`-Sign` Tier 2 CLI, `-SignedUpgradeService` + `-PhoneCosign` Tier 1 daemon)
  - `teamy-mover` (`ae528ca`): `install.ps1`, `update.ps1` (`-Sign`, `-SignScripts`)
  - `teamy-git` (`5aca4fd`): `install.ps1`, `update.ps1` (`-Sign`, `-SignScripts`)
  - `teamy-transcriber` (`4dcfc92`): `update.ps1`, `tools/install-cuda-native.ps1` (`-Sign`, `-SignScripts`; signs after PE resource mutation and before runtime probe/relaunch)
  - `teamy-zerogrep` (`c6fd841`): `install.ps1`, `update.ps1` (`-Sign`, `-SignScripts`)
  - `teamy-instagram` (`e5b8e47`): `update.ps1` (`-Sign`, `-SignScripts`)
  - `teamy-downloader` (`f7918ee`): `update.ps1` (`-Sign`, `-SignScripts`)
- Verified every modified `.ps1` with PowerShell's AST parser (0 parse errors) and missing-broker fail-fast checks.
- **Remaining to mark `[x]`:** Wire `Cloud-Terrastodon` once the concurrent agent session there completes, and run `-Sign` / `-SignScripts` installs on the primary desktop to verify `Get-AuthenticodeSignature` == `Valid` across the installed fleet.
**Work:**
- Add opt-in Tier 2 signing hooks to install/update scripts across the fleet (no-op when no signing config is present, keeping standalone/work builds clean):
  - `teamy-broker` (`package-broker.ps1` / install workflow)
  - `teamy-mft` (`install.ps1` — CLI binary + Tier 1 service binary)
  - `teamy-mover`
  - `teamy-git`
  - `teamy-transcriber` (`update.ps1`)
  - `teamy-zerogrep` (`install.ps1`)
  - `teamy-instagram` (`update.ps1`)
  - `teamy-downloader` (`update.ps1`)
  - `Cloud-Terrastodon`
- Sign shared `.ps1` scripts via `Set-AuthenticodeSignature` during release/install steps.

**Target acceptance matrix:**

| Target | Signing Tier | Standalone/Work Unsigned Build | Status & Verification |
|---|---|---|---|
| `teamy-mft-daemon` | Tier 1 (+ Phase 4 phone co-sig) | Daemon optional; CLI works unsigned | **Live verified** (`76d3e8d`, zero UAC, `WinVerifyTrust` Valid); Phase 4 co-sig wired (`6ea1011`) |
| `teamy-broker` | Tier 2 | Supported | Wired (`c8cd87a`, `package-broker.ps1 -Sign`); ready for live `-Sign` check |
| `teamy-mover` | Tier 2 (+ persistent Android APK keystore) | Supported | Wired (`ae528ca`, `-Sign` / `-SignScripts`, AST OK) |
| `teamy-git` | Tier 2 | Supported | Wired (`5aca4fd`, `-Sign` / `-SignScripts`, AST OK) |
| `teamy-transcriber` | Tier 2 | Supported | Wired (`4dcfc92`, `-Sign` / `-SignScripts`, AST OK) |
| `teamy-zerogrep` | Tier 2 | Supported | Wired (`c6fd841`, `-Sign` / `-SignScripts`, AST OK) |
| `teamy-instagram` | Tier 2 | Supported | Wired (`e5b8e47`, `-Sign` / `-SignScripts`, AST OK) |
| `teamy-downloader` | Tier 2 | Supported | Wired (`f7918ee`, `-Sign` / `-SignScripts`, AST OK) |
| `Cloud-Terrastodon` | Tier 2 | Supported | Deferred (concurrent agent active in repo) |
| Shared `.ps1` scripts | Tier 2 | Supported under `RemoteSigned` | Wired (`-SignScripts` across 6 repos via `teamy-broker sign`) |

**Completion criteria:** Every installed binary on the primary desktop verifies `Status = Valid` under `Get-AuthenticodeSignature` against `Teamy Personal Root CA`, while unconfigured work machines build and run cleanly from source with zero signing dependency.

---

## 6. Overall completion criteria & risks

### Release-level acceptance
- `teamy-mft-daemon` upgrades end-to-end from an unprivileged shell with zero UAC prompts after one-time desktop bootstrap.
- Both single-use per-hash approval and explicit short time-boxed iteration grants (e.g., `10m`/`30m`) work and revoke cleanly across desktop and phone.
- Downgrade/replay, unpinned-cert (including Tier 2 or Microsoft-signed binaries), tampered-file, and symlink/TOCTOU attacks are all covered by automated regression tests.
- Work-computer daemon-free `teamy-mft` builds require zero signing setup and keep UAC-per-sync intact.
- `./check-publication.ps1` passes cleanly in `teamy-broker`.

### Key risks and mitigations
- **Lost or broken phone:** Local Windows Admin UAC (`teamy-mft service upgrade` / `teamy-broker phone revoke`) always recovers and re-pins without lockout.
- **Root CA loss:** Offline Root CA lives in 1Password (never machine-local TPM-only), surviving hardware replacement.
- **Tier 2 key misuse:** `teamy-mft-daemon` pins strictly to the Tier 1 leaf thumbprint, so Tier 2 session convenience can never escalate to `LocalSystem`.
- **Running-service boot crash after swap:** `teamy-mft.exe.prev` stays in `%ProgramData%\teamy_mft\bin\` until the new daemon passes startup health; local elevated `teamy-mft service upgrade` restores immediately if needed.
