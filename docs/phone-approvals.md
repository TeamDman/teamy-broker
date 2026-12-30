# Phone approvals

The resident broker supports an explicitly enrolled phone for shared approval previews. Enrollment alone grants no credential access. A separate, short-lived authorization is required for each exact credential request. Building this source does not install an APK or broker, restart a daemon, arm pairing, or change stored trust.

## Dependencies and offline checks

The complete host sequence requires PowerShell 7 or later and JDK 17 or later, in addition to the installed Rust toolchains and pinned Java dependencies.

The Windows broker uses the pinned official Google Java UKEY2 implementation for initial human comparison, then TLS 1.3 with mutual certificate authentication for enrolled connections. The existing JDK must provide `java`, `javac`, and `jar`. `pairing/java/dependencies-lock.json` pins the local dependency files; `vendor-lock.json` pins the retained upstream sources. Populate the ignored `pairing/java/deps` directory with the separately obtained matching files before building. The build script verifies hashes and fails on missing or mismatched inputs; it downloads nothing and executes no upstream build script. Keep the source locks and vendored UKEY2 `LICENSE`/`NOTICE`; see [pairing ownership and provenance](mobile-handoff.md#pairing-implementation-and-provenance).

Run from the repository root with the required Rust toolchains and dependencies already available:

```powershell
.\pairing\java\build.ps1 -Test
.\android\check-java.ps1
rustup run nightly -- cargo fmt --all -- --check
cargo clippy --offline --workspace --all-targets --all-features --no-deps -- -D warnings
cargo build --offline --workspace --bins --examples
cargo test --offline --workspace --features extended_observability -- --test-threads=1
```

Build the examples before tests: provider cancellation launches `synthetic_op_wait`, and logging tests launch `synthetic_logging_cli`. Keep tests marked `ignore` excluded unless their native storage, scheduler, or private-desktop requirements have been separately reviewed. Normal tests use synthetic adapters, isolated pipe endpoints, temporary state, and loopback peers.

Android APK packaging additionally requires an existing approved Android SDK platform 35/36, build tools, and an explicitly selected signing key. `android/build-debug.ps1` produces the synthetic debug package. `android/build-release.ps1` requires an existing private signing identity, password environment-variable names, and its expected fingerprint; it does not create a key or install/pair a device. The public debug signer is unsuitable for real credentials.

## Runtime configuration

Use the same executable to configure and change phone settings; rebuilding does not select a device. With the daemon stopped, supply the seven ordinary settings through the CLI:

```powershell
teamy-broker phone configure --desktop-ip DESKTOP_TAILNET_IP --phone-ip PHONE_TAILNET_IP --desktop-node DESKTOP_NODE_ID --phone-node PHONE_NODE_ID --tailnet-user NUMERIC_USER_ID --phone-name PHONE_DNS_NAME --java-executable ABSOLUTE_JAVA_EXE_PATH
teamy-broker phone config show
teamy-broker phone config show --connection-string
teamy-broker phone config validate
```

Replace the uppercase placeholders with your values. Leaf `--help` describes every flag. `phone config show` reports schema and Java availability without private identifiers or paths; add `--show-values` to disclose them explicitly, or `--connection-string` to emit the non-secret one-line `teamy-broker-connect://v1?desktop=...&phone=...&desktop_node=...&phone_node=...` setup URI shared with Android. Validation checks the stored profile and Java file, without contacting Tailscale, connecting to a phone or changing trust. Use text or JSON output (`--json` or `--output-format json`) for these commands.

The commands read and write `phone-profile.json` under the normal application configuration directory. `TEAMY_BROKER_HOME_DIR` or the configuration commands' `--app-home` option can select an absolute directory. Set `TEAMY_BROKER_HOME_DIR` to that same directory when starting `serve`; `serve` has no `--app-home` option. A configuration override does not move the protected per-user enrollment identity. Reading legacy configuration upgrades it in memory without rewriting it. Explicit configure writes the current schema through a synced temporary file and atomic replacement.

An active daemon excludes configuration writes through its existing first-instance pipe ownership. An enrolled identity permits an identical profile only. To change an enrolled peer or JDK setting, explicitly revoke the relationship, stop the broker, configure it, start it, and pair again. A new pairing attempt creates a fresh desktop identity for the current address. Invalid input, unavailable identity storage or failed publication cannot silently replace trust or partially overwrite the profile. Configure never starts the service or enrolls a phone.

On Android, open **Step 1 — Connect to Desktop**, paste the `teamy-broker-connect://v1?...` connection string (or tap **Paste & Apply Connection String** directly from the clipboard) — or expand **Manual fields (IPs & Node IDs)** to enter the four values individually. Stop active pairing and the approval connection first. Changed settings are rejected while paired; explicitly use **Forget Phone Identity** on the phone and run `teamy-broker phone revoke` on desktop before replacing them. Saving identical settings preserves trust. Android parses the connection string strictly (`PhoneConnectionString`) and stores the four values as one committed configuration row, so a failed save cannot activate a partial profile.

The former environment-loading and dummy-tailnet launch scripts were removed: the Rust runtime now reads the configured profile directly. Existing ignored private files are not migrated or deleted by the cleanup; configure the selected runtime home through the commands above.

The listener checks the actual socket peer and local node through Tailscale metadata against that exact configured scope; there is no arbitrary-host or all-interface fallback. Listener admission and worker startup share one profile snapshot. Missing, invalid or changed configuration invalidates ongoing work. Use the CLI workflow instead of editing an enrolled profile by hand.

For phone support, distribute the compiled Java worker and pinned dependencies beside the broker executable. After building the Rust binary and running `pairing/java/build.ps1`, `package-broker.ps1 -BinaryPath <built-executable> -OutputDirectory <new-directory>` creates a standalone package. Pass optional `-Sign` to Authenticode-sign the packaged `teamy-broker.exe` via `teamy-broker sign --tier app-code-signing` before recording package hashes (omitting `-Sign` preserves standalone unsigned packaging). The destination must not exist. The helper verifies the Java build receipt, source/dependency locks and runtime hashes, copies required licenses, and records relative package hashes. Keep the executable and its sibling `pairing` directory together when moving the package. Production lookup uses that directory and the configured Java executable, without the source checkout. Packaging does not install, start or pair anything.

## Phone profile schema

New runtime profiles must include the top-level field `"schema_version": 1`. Version 1 keeps the existing fields:

- `TEAMY_BROKER_DESKTOP_IP` and `TEAMY_BROKER_PHONE_IP`: distinct IPv4 addresses within the Tailscale range
- `TEAMY_BROKER_DESKTOP_NODE` and `TEAMY_BROKER_PHONE_NODE`: node identities
- `TEAMY_BROKER_TAILNET_USER`: a nonzero user ID, written as a JSON number; quoted numeric IDs remain accepted
- `TEAMY_BROKER_PHONE_NAME`: the expected phone node name
- `TEAMY_BROKER_JAVA`: an absolute Java executable path

The reader checks the schema version before decoding the profile fields. Missing `schema_version`, or an explicit value of `0`, selects the legacy layout. That layout has the same seven fields and upgrades to version 1 without changing the peer scope. The migration report identifies the source version and includes a diagnostic. File loading logs that diagnostic and leaves the file unchanged.

`PhoneProfile::parse_json` returns the runtime profile and migration report. `PhoneProfile::to_json` validates the profile and serializes version 1, including its version field. `phone configure` owns supported writes and their enrollment checks. Reading never rewrites configuration.

Malformed versions and unsupported versions fail. The reader does not retry them as legacy profiles. Both supported layouts enforce the same peer and Java-path validation. Configuration files remain limited to 8192 bytes, and load failures retain their underlying I/O, UTF-8, and JSON errors.

The implementation follows the [Facet JSON versioning approach](https://teamdman.github.io/teamy-docs/facet-json-versioning.html): version preflight, separate schema types, and an explicit upgrade. Future schema changes must add a version-specific type and conversion, with historical-input and unsupported-version tests.

## Interactive wizard & explicit enrollment

For guided end-to-end setup, pairing, and hardware co-signer registration with native scrollback logs above an inline Ratatui viewport on `stderr`, run:

```powershell
teamy-broker phone wizard
```

The wizard checks broker readiness (with `[s]` to start the daemon), validates `phone-profile.json` and copies the non-secret `teamy-broker-connect://v1?...` string to the Windows clipboard (`[c]`), arms the 5-minute enrollment window (`[p]`), displays the live 4-group UKEY2 comparison code with optional manual entry confirmation (`[t]`, never auto-filled), revokes with explicit confirmation (`[r]` -> `[y]`), and polls until the phone registers its hardware co-signer key so you can copy `teamy-mft service upgrade --pin-phone-cosigner-spki <SPKI>` (`[e]`). Passing `--no-ui` (or redirecting `stderr`) prints a plain non-interactive status report instead.

Enrollment, relationship status and authorization commands contact an already-running compatible resident through its secured same-user named pipe; they never autostart it. Coordinate the phone and desktop before arming enrollment. Inspect the current relationship first:

```powershell
teamy-broker phone list
teamy-broker phone status
teamy-broker phone pair
```

`phone pair` returns an opaque `pairing_attempt_id`, includes the non-secret `connection_string` when `phone-profile.json` is configured, and arms one five-minute window. A paired phone cannot be silently replaced: replacement requires explicit revocation first. Starting the phone's pairing action must occur within that original window; neither inspection nor confirmation renews it.

Compare every group of the code shown independently on the phone and desktop, then explicitly confirm on both devices. The native desktop dialog defaults to rejection. The following optional CLI controls address only the exact attempt UUID returned above:

```powershell
teamy-broker phone inspect --attempt-id ATTEMPT_UUID
teamy-broker phone confirm --attempt-id ATTEMPT_UUID --comparison-stdin
teamy-broker phone cancel --attempt-id ATTEMPT_UUID
```

Inspection intentionally displays the active comparison and expiry. Treat that output as local pairing material. Confirmation reads the independently supplied phone comparison from stdin: one line, at most 128 bytes, with up to five minutes for input; Enter or piped EOF terminates it, and Ctrl+C cancels the owned input worker. This wait does not extend the original pairing window. Do not put the comparison in command arguments, logs, or shell history, and never automatically feed desktop inspection output into confirmation. There is no latest-attempt, wildcard, or blind-confirm operation. Three wrong codes close the comparison; stale, expired, replayed, or cancelled attempts reject. Native and CLI confirmation share one atomic decision. Cancellation affects only the identified pending comparison.

After enrollment, start the phone's approval connection from the visible app with notifications enabled. Its nonexported foreground service has an ongoing Stop notification and bounded reconnect backoff. It is not boot-started or sticky. Phone process death/force-stop requires reopening and starting it. Sleep, Doze, OEM restrictions, or network loss can delay notifications; they do not extend approval deadlines.

Desktop identity state uses current-user DPAPI; Android uses a nonexportable Keystore key and a transactional private identity selection. Mutual TLS checks the enrolled leaf identity. Application messages bind the relationship generation, fresh connection session, increasing sequence, and exact request ID. TLS resumption and early data are disabled. This remains a cooperative same-user broker boundary, not remote APK attestation or protection against a compromised OS.

Android publishes the selected key alias and desktop pin together through `IdentitySelectionStore` using a SQLite transaction with `synchronous=FULL`. `DurableIdentitySelection` reads committed state instead of caching an uncommitted candidate. Legacy preferences remain a read-only fallback until a selection record exists; Forget commits an empty selection before key deletion so that fallback cannot restore old trust. Host tests exercise failure/restart/retry through an injected store, not physical-device storage fault injection.

## Connection deadlines

Human comparison and network operations have different budgets. Enrollment retains its original five-minute window. The current resident transport uses a ten-second idle-first-byte wait and a separate five-second deadline to assemble the rest of a frame. A slow byte stream cannot continually renew frame assembly. Server writes are bounded to five seconds. See `src/broker/phone/{timing,message_read,transport}.rs`.

Android's `PhoneTiming` sets a three-second TCP connect timeout, a 25-second connection operation, a 30-second exchange and a five-second outbound write budget. These whole-operation budgets account for the server's peer checks. `OperationDeadline` cancels completed timers without closing a later replacement socket. Reconnect creates a fresh session and sequence and reconciles current state; it never renews a request's 60-second lifetime or a credential's 15-minute lease. A deadline category identifies the observed timer boundary, not the underlying cause of a network disconnect or device scheduling delay.

## Previews and credential actions

`teamy-broker preview` is proposal-only. `teamy-broker preview --show-test-dialog` opens a deliberate no-vault test request. Desktop and phone contend on one authoritative request; the first valid decision wins. X/Esc dismisses the desktop presentation while the shared request remains pending. Cancellation and the original 60-second wall/monotonic deadline reject late decisions. Previews create no credential lease or provider read.

`phone authorize` grants the next exact matching credential request once, within five minutes. It requires `--account`, `--secret-ref`, `--requesting-app`, `--purpose`, and `--destination`; the backend is always Memory. Without `--supply`, it allows the shared request to ask the desktop's fixed 1Password adapter for that exact item. `--supply` additionally permits explicit value entry on the phone or desktop. Authorization itself neither reads nor supplies a credential. It is memory-only, consumed once, and cleared on restart/revocation; it does not broaden durable enrollment scope.

When `auto_route_to_connected_phone` is enabled in `preferences.json` (the default; toggle with `teamy-broker config set --auto-route-phone true|false`), an online connected paired phone over mutual-TLS 1.3 automatically receives real `acquire`, `sign`, and `sign-apk` requests in parallel with the desktop dialog (and acts as the sole interactive channel when desktop dialogs are suppressed in fullscreen or unavailable). For `acquire`, the operator can supply the secret directly from mobile 1Password over the authenticated TLS channel without invoking desktop `op read` / Windows Hello, or tap **Use Desktop 1Password** when at the desk. Synthetic fixtures are never auto-routed and always require explicit `phone authorize --synthetic-fixture`.

For broker-internal code signing (`sign-artifact-v1`, covering Tier 1 `privileged-service-update` and Tier 2 `app-code-signing` / `sign-apk`), the phone displays the tier badge, target app/artifact, exact pre-sign SHA-256, OS-verified caller process chain, friendly vault/item display name, and encrypted PFX cache state. Desktop caches ONLY the passphrase-encrypted PKCS#12/PFX blob in per-user DPAPI (`signing-pfx-cache-v1.dpapi`) after a successful sign — NEVER the passphrase. An encrypted PFX without its passphrase grants zero signing capability; when cached, the phone prompts only for the short passphrase from mobile 1Password (zeroized immediately after signing, or held ephemerally in RAM only for an explicitly authorized tier-capped iteration window). On a cold cache, the phone accepts both the encrypted PFX/keystore Base64 (bounded to 24 KiB in a separate binary TLS frame) and the passphrase so the encrypted PFX is staged for future passphrase-only signing. When `--phone-cosign` is enabled for Tier 1 service updates, the Android app immediately polls for and surfaces the chained Phase 4 `update-cosign-v1` hardware ECDSA P-256 confirmation right after Authenticode signing completes.

The desktop broker server owns the single authoritative deadline (`ApprovalDeadline`) for every active approval (`no-vault-preview-v1`, `credential-use-v1`, and `sign-artifact-v1`). Tapping `+30s` on either the desktop dialog or the Android approval card advances that server-owned deadline up to the 300-second ceiling, increments `extension_count` and `extension_added_secs`, and synchronizes `started_unix_ms`, `expires_unix_ms`, and extension counts to both devices (`Started HH:MM:SS · Xs ago`, `Ns left`, and `+Ns added (K× +30s)`). On Android, paired devices land directly on a calm connected approvals screen that auto-starts the foreground approval connection on launch, moving connection setup, UKEY2 pairing, hardware co-signer SPKI, and **Forget Phone Identity** behind an explicit **Servers & Setup** browser view reachable from the bottom dock (unpaired launches land directly on setup). For mobile 1Password supply, Android builds the native `onepassword://open/i?a=...&v=...&i=...&h=my.1password.com` deep link when 26-character vault/item IDs are present (falling back smoothly to launching 1Password directly) and copies the item search hint before opening 1Password in one tap (**Copy Name & Open 1P**). `FLAG_SECURE` is dynamically scoped so screenshots stay allowed on idle, status, and standard masked approval screens, while engaging automatically whenever secret/passphrase/PFX text fields hold input or are unmasked, an account ID is revealed, or the operator enables **Block screenshots everywhere** in the bottom Settings sheet.

Provider retrieval and explicit supply compete for one winning value. Values are bounded to 4,096 bytes and carried separately from JSON metadata. Revocation, cancellation, original approval expiry, and relationship generation are checked again before cache publication. A real desktop-read approval defaults strictly to a 15-minute non-remembered memory lease; the phone may optionally submit `duration_seconds` (`900`, `3600`, `14400`, `86400`, or `604800`) filtered by `max_grant_duration_seconds` and re-validated server-side against `UserPreferences::max_grant_duration` to create a remembered consent grant (active lease capped at 24 hours, wiped on restart; consent metadata persisted in `grants-v1.dpapi`). Synthetic fixtures, no-vault previews, and manual credential supply always stay at a single non-remembered 15-minute lease (or no lease for previews). Exact matching request metadata can reuse a live lease across same-user callers; connected PID is an approval diagnostic, not persistent consumer isolation. Purge cannot revoke caller copies or upstream tokens.

The debug Android package accepts only the explicitly authorized built-in synthetic fixture. `phone authorize --synthetic-fixture` requires every field to equal `src/broker/synthetic_credential_fixture.rs`; the consumer must use the typed `Client::acquire_fixture` operation. Fixture acquisition skips existing cached leases and cannot fall back to desktop approval or a real provider. Its provider result and accepted entered value are fixed constants. A vault or reference named "Synthetic" does not make an ordinary request a fixture. Real credential requests require a reviewed non-debuggable release package, private signer, separately enrolled identity, and explicit exact-action authorization; a build or update grants none of these.

## Hardware update co-signing (`phone-cosign-v1`)

In addition to its mutual-TLS 1.3 transport key, the Android app generates a dedicated, non-exportable ECDSA P-256 key in Android Keystore under alias `teamy-update-cosigner-p256-v1` (restricted to `SHA-256` digest only, never `NONE`, and requiring an unlocked device on Android 9+). When the paired phone connects, it registers its X.509 DER `SubjectPublicKeyInfo` (`register-cosigner`). The desktop broker validates the key through Windows CNG (`ECDSA_P256`, 256-bit), pins it in the DPAPI phone identity record, accepts idempotent re-registration, rejects silent replacement with a different key, and clears it on `phone revoke` (while Android's explicit **Forget Phone Identity** deletes the Keystore key).

Inspect and verify the enrolled co-signer public key on desktop (and compare its SHA-256 fingerprint against **Step 3 — Hardware Co-Signer & Advanced** on the phone):

```powershell
teamy-broker phone cosigner export --json
```

Request a verified hardware co-signature over an existing `SignedUpdateManifest` JSON file, or chain co-signing directly onto a Tier 1 Authenticode signing command:

```powershell
teamy-broker phone cosigner sign --manifest <manifest.json> --cosignature-out <manifest.cosig> --json
teamy-broker sign <candidate.exe> --tier privileged-service-update --target-app teamy-mft-daemon --purpose "Sign daemon update" --manifest-out <manifest.json> --app-version <ver> --git-revision <rev> --update-sequence <n> --phone-cosign --cosignature-out <manifest.cosig>
```

On Android, `update-cosign-v1` enforces the same verified release-package boundary as real credentials (`CredentialReleaseIdentity.allowed(..., false)`), displays every manifest field (`target_service`, `app_version`, `git_revision`, `update_sequence`, `build_unix_ms`, `exe_sha256`), and signs the exact canonical UTF-8 manifest payload (`teamy-mft-signed-update-manifest-v1\n...`) with `SHA256withECDSA` only when the operator taps **Co-Sign with Hardware Key**. The desktop broker verifies the returned `cosign` signature via Windows CNG `BCryptVerifySignature` against the stored phone SPKI before returning `PhoneCosignManifestResult`. Forged, wrong-key, or tampered signatures are rejected without resolving the request; client EOF, 60-second expiry, denial, or `phone revoke` fail closed immediately.

## Revocation and interrupted enrollment

```powershell
teamy-broker phone revoke
```

Revocation durably removes the accepted phone certificate, changes the relationship generation, clears pending per-action permissions, cancels credential approval/pairing state, and causes the resident listener/connection to close. A revoked identity must complete a fresh human comparison before reconnecting. The phone's explicit Forget action separately clears its selected desktop pin and key state; do not assume a desktop revoke performs that phone-side action.

Enrollment commits desktop trust before the final acknowledgment. Losing that acknowledgment can leave one device reporting incomplete enrollment while the other retained a relationship. Inspect both sides instead of retrying blindly. If recovery requires replacement, coordinate an explicit desktop revoke and a fresh pairing window with the intended phone identity. Do not silently restore trust, bypass comparison, or infer successful enrollment from an accepted TCP connection. A debug-to-release package change has a different Android UID and separate identity state; installation does not migrate or replace an existing relationship.

Host tests establish protocol and state-machine behavior. They do not establish hardware-backed key availability, physical-phone notification delivery, Autofill behavior, or sustained sleep/Doze reliability. No installation, daemon restart, identity replacement, or real credential action is part of the offline checks above.
