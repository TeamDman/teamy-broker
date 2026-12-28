package dev.teamy.broker.dummy;

import android.app.*;
import android.content.*;
import android.content.pm.ServiceInfo;
import android.os.*;
import java.util.Arrays;
import java.util.Objects;
import java.util.concurrent.*;
import java.util.concurrent.atomic.AtomicBoolean;
import org.json.JSONObject;

/** User-started service; every shared UI/notification mutation belongs to one generation. */
public final class PhoneService extends Service {
    static final class State {
        final PhoneService service;
        final String status;
        final Pending pending;
        State(PhoneService service, String status, Pending pending) {
            this.service = service;
            this.status = status;
            this.pending = pending;
        }
    }

    private static final ServiceGeneration<State> STATE = new ServiceGeneration<>(new State(null, "Stopped", null));
    static State snapshot() { return STATE.snapshot(); }

    private long generation;
    private final SocketOwner sockets = new SocketOwner();
    private volatile PhoneConnection connection;
    private volatile boolean stopped;
    private boolean actorStarted;
    private PairingForeground.Lease pairingOwner;
    private final Handler pairingUi = new Handler(Looper.getMainLooper());
    private final Runnable pairingWatch = new Runnable() {
        public void run() {
            if (pairingOwner == null) return;
            NotificationManager manager = getSystemService(NotificationManager.class);
            android.app.NotificationChannel channel = manager.getNotificationChannel("approval-connection");
            if (stopped || !pairingOwner.client.live() || !manager.areNotificationsEnabled() || channel == null || channel.getImportance() == NotificationManager.IMPORTANCE_NONE) {
                requestStop();
                return;
            }
            pairingUi.postDelayed(this, 250);
        }
    };
    private ExecutorService actor;
    private ApprovalNotifications notifications;
    private final ArrayBlockingQueue<Decision> decisions = new ArrayBlockingQueue<>(4);

    static final class Pending implements SupplyRequest {
        final String id;
        volatile ApprovalTimeline timeline;
        volatile long deadline;
        String app, reference, purpose, destination, account;
        String displayLabel, callerChain;
        boolean supply, credential, syntheticFixture, cosign, signing;
        UpdateManifestPayload updateManifest;
        SigningPayload signingPayload;
        long maxGrantDurationSeconds;
        String providerState = "idle";
        final AtomicBoolean submitted = new AtomicBoolean();
        final AtomicBoolean extending = new AtomicBoolean();

        Pending(String id, ApprovalTimeline timeline, long remaining) {
            this.id = id;
            this.timeline = timeline;
            this.deadline = SystemClock.elapsedRealtime() + remaining;
        }

        public String id() { return id; }
        public boolean supplyAllowed() { return supply; }
        public boolean fixture() { return syntheticFixture; }
        public boolean submitted() { return submitted.get(); }
        public void markSubmitted() { submitted.set(true); }
        public boolean live() {
            return System.currentTimeMillis() < timeline.expiresUnixMs
                && SystemClock.elapsedRealtime() < deadline;
        }
        boolean canExtend() {
            return live() && !submitted.get() && !extending.get() && timeline.canExtend();
        }
    }

    private static final class Decision {
        final String id, value;
        final byte[] secret;
        final byte[] pfxBase64;
        final Long durationSeconds;
        final boolean cosign;
        final boolean signingSupply;
        final boolean extend;
        final boolean followUpFastPoll;
        final UpdateManifestPayload manifest;

        Decision(String i, String v, Long d, boolean fastPoll) {
            this(i, v, null, null, d, false, false, false, fastPoll, null);
        }

        Decision(String i, String v, byte[] s, Long d) {
            this(i, v, s, null, d, false, false, false, false, null);
        }

        private Decision(
            String i,
            String v,
            byte[] s,
            byte[] pfx,
            Long d,
            boolean c,
            boolean ss,
            boolean ext,
            boolean fastPoll,
            UpdateManifestPayload m
        ) {
            id = i;
            value = v;
            secret = s;
            pfxBase64 = pfx;
            durationSeconds = d;
            cosign = c;
            signingSupply = ss;
            extend = ext;
            followUpFastPoll = fastPoll;
            manifest = m;
        }

        static Decision cosign(String i, String v, UpdateManifestPayload m) {
            return new Decision(i, v, null, null, null, true, false, false, false, m);
        }

        static Decision signingSupply(String i, byte[] passphrase, byte[] pfx, Long d, boolean fastPoll) {
            return new Decision(i, null, passphrase, pfx, d, false, true, false, fastPoll, null);
        }

        static Decision extend(String i) {
            return new Decision(i, null, null, null, null, false, false, true, false, null);
        }

        void clear() {
            if (secret != null) Arrays.fill(secret, (byte) 0);
            if (pfxBase64 != null) Arrays.fill(pfxBase64, (byte) 0);
        }
    }

    static boolean submitExtend(String id) {
        State state = STATE.snapshot();
        PhoneService service = state.service;
        if (service == null || id == null) {
            return false;
        }
        final boolean[] queued = {false};
        STATE.update(service.generation, current -> {
            Pending request = current.pending;
            if (service.stopped
                || service.connection == null
                || request == null
                || !request.id.equals(id)
                || !request.canExtend()) {
                return null;
            }
            queued[0] = service.decisions.offer(Decision.extend(id));
            if (queued[0]) {
                request.extending.set(true);
            }
            return current;
        }, ignored -> {});
        return queued[0];
    }

    static boolean submit(String id, String decision) {
        return submit(id, decision, null);
    }

    static boolean submit(String id, String decision, ApprovalDuration duration) {
        State state = STATE.snapshot();
        PhoneService service = state.service;
        if (service == null || !(decision.equals("approve") || decision.equals("deny") || decision.equals("cancel"))) {
            return false;
        }
        if (!"approve".equals(decision) && duration != null) {
            return false;
        }
        final boolean[] queued = {false};
        STATE.update(service.generation, current -> {
            Pending request = current.pending;
            if (service.stopped || service.connection == null || request == null || !request.live() || !request.id.equals(id) || request.cosign) {
                return null;
            }
            if (request.submitted.get() || ("approve".equals(decision) && request.credential && !request.providerState.equals("idle"))) {
                return null;
            }
            Long wireDuration = null;
            boolean fastPoll = false;
            if ("approve".equals(decision)) {
                if (request.signing && request.signingPayload != null) {
                    ApprovalDuration validated = ApprovalDuration.validateForTier(
                        duration,
                        request.signingPayload.tier,
                        request.signingPayload.maxGrantDurationSeconds
                    );
                    if (validated == null) return null;
                    wireDuration = validated.wireSeconds();
                    fastPoll = request.signingPayload.isTier1();
                } else {
                    ApprovalDuration validated = ApprovalDuration.validateSelection(
                        duration,
                        request.credential,
                        request.syntheticFixture,
                        request.maxGrantDurationSeconds
                    );
                    if (validated == null) return null;
                    wireDuration = validated.wireSeconds();
                }
            }
            queued[0] = service.decisions.offer(new Decision(id, decision, wireDuration, fastPoll));
            if (queued[0] && (!"approve".equals(decision) || !request.credential)) {
                request.submitted.set(true);
            }
            return current;
        }, ignored -> {});
        return queued[0];
    }

    static boolean submitSigningSupply(String id, byte[] passphrase, byte[] pfxBase64, ApprovalDuration duration) {
        State state = STATE.snapshot();
        PhoneService service = state.service;
        final boolean[] queued = {false};
        try {
            if (service == null || id == null || passphrase == null || passphrase.length == 0 || passphrase.length > SigningSupplyInput.MAX_PASSPHRASE_BYTES) {
                return false;
            }
            if (pfxBase64 != null && (pfxBase64.length == 0 || pfxBase64.length > SigningSupplyInput.MAX_PFX_BASE64_BYTES)) {
                return false;
            }
            STATE.update(service.generation, current -> {
                Pending request = current.pending;
                if (service.stopped
                    || service.connection == null
                    || request == null
                    || !request.live()
                    || !request.id.equals(id)
                    || !request.signing
                    || request.signingPayload == null
                    || request.submitted.get()) {
                    return null;
                }
                if (pfxBase64 == null && !request.signingPayload.pfxCached) {
                    return null;
                }
                ApprovalDuration validated = ApprovalDuration.validateForTier(
                    duration,
                    request.signingPayload.tier,
                    request.signingPayload.maxGrantDurationSeconds
                );
                if (validated == null) return null;
                queued[0] = service.decisions.offer(Decision.signingSupply(
                    id,
                    passphrase,
                    pfxBase64,
                    validated.wireSeconds(),
                    request.signingPayload.isTier1()
                ));
                if (queued[0]) {
                    request.submitted.set(true);
                }
                return current;
            }, ignored -> {});
            return queued[0];
        } finally {
            if (!queued[0]) {
                if (passphrase != null) Arrays.fill(passphrase, (byte) 0);
                if (pfxBase64 != null) Arrays.fill(pfxBase64, (byte) 0);
            }
        }
    }

    static boolean submitCosign(String id, String decision) {
        State state = STATE.snapshot();
        PhoneService service = state.service;
        if (service == null || !(decision.equals("approve") || decision.equals("deny") || decision.equals("cancel"))) {
            return false;
        }
        final boolean[] queued = {false};
        STATE.update(service.generation, current -> {
            Pending request = current.pending;
            if (service.stopped || service.connection == null || request == null || !request.live() || !request.id.equals(id) || !request.cosign || request.updateManifest == null || request.submitted.get()) {
                return null;
            }
            queued[0] = service.decisions.offer(Decision.cosign(id, decision, request.updateManifest));
            if (queued[0]) request.submitted.set(true);
            return current;
        }, ignored -> {});
        return queued[0];
    }

    static boolean supply(String id, byte[] bytes) {
        State state = STATE.snapshot();
        PhoneService service = state.service;
        if (service == null) {
            if (bytes != null) Arrays.fill(bytes, (byte) 0);
            return false;
        }
        return SupplyDispatcher.enqueue(STATE, service.generation, id, bytes, new SupplyDispatcher.Adapter<State>() {
            public boolean ready(State current) { return current.service == service && !service.stopped && service.connection != null; }
            public SupplyRequest pending(State current) { return current.pending; }
            public boolean offer(State current, String requestId, byte[] value) { return service.decisions.offer(new Decision(requestId, null, value, null)); }
        });
    }

    private void clearDecisions() {
        Decision d;
        while ((d = decisions.poll()) != null) d.clear();
    }

    @Override public IBinder onBind(Intent intent) { return null; }

    @Override public void onCreate() {
        super.onCreate();
        notifications = new ApprovalNotifications(this);
        actor = Executors.newSingleThreadExecutor();
        generation = STATE.begin(new State(this, "Stopped", null), notifications::clear);
    }

    private void status(String value) {
        STATE.update(generation, current -> stopped ? null : new State(this, value, current.pending), ignored -> {});
    }

    private void requestStop() {
        STATE.update(generation, current -> { stopSelf(); return current; }, ignored -> {});
    }

    private void clearPending() {
        STATE.update(generation, current -> new State(this, current.status, null), ignored -> notifications.clear());
    }

    @Override public int onStartCommand(Intent intent, int flags, int startId) {
        if (intent == null || "stop".equals(intent.getAction())) {
            requestStop();
            return START_NOT_STICKY;
        }
        if ("pairing".equals(intent.getAction())) {
            startPairing(intent);
            return START_NOT_STICKY;
        }
        if (pairingOwner != null) return START_NOT_STICKY;
        if (!"start".equals(intent.getAction()) || !PhoneIdentity.paired(this) || !getSystemService(NotificationManager.class).areNotificationsEnabled()) {
            status("Enable notifications and pair first");
            requestStop();
            return START_NOT_STICKY;
        }
        if (actorStarted || stopped || !STATE.current(generation)) return START_NOT_STICKY;
        try {
            foreground(false);
            if (stopped || !STATE.current(generation)) return START_NOT_STICKY;
            actorStarted = true;
            actor.execute(this::run);
        } catch (Exception ignored) {
            status("Foreground service unavailable; open app and check permissions");
            requestStop();
        }
        return START_NOT_STICKY;
    }

    private void foreground(boolean pairing) throws Exception {
        String channel = "approval-connection";
        NotificationManager manager = getSystemService(NotificationManager.class);
        manager.createNotificationChannel(new NotificationChannel(channel, "Approval connection", NotificationManager.IMPORTANCE_LOW));
        if (manager.getNotificationChannel(channel).getImportance() == NotificationManager.IMPORTANCE_NONE) {
            throw new Exception("connection channel blocked");
        }
        PendingIntent open = PendingIntent.getActivity(this, 3, new Intent(this, BrokerActivity.class), PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT);
        PendingIntent stop = PendingIntent.getService(this, 4, new Intent(this, PhoneService.class).setAction("stop"), PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT);
        Notification notification = new Notification.Builder(this, channel)
            .setSmallIcon(android.R.drawable.ic_lock_lock)
            .setContentTitle(pairing ? "Teamy pairing connection" : "Teamy approval connection")
            .setContentText(pairing ? "Temporary comparison · stops on cancel or expiry" : "Tailscale · listening for desktop approval & signing requests")
            .setContentIntent(open)
            .setOngoing(true)
            .setVisibility(Notification.VISIBILITY_SECRET)
            .addAction(new Notification.Action.Builder(null, "Stop", stop).build())
            .build();
        STATE.update(generation, current -> {
            if (stopped) return null;
            startForeground(2, notification, ServiceInfo.FOREGROUND_SERVICE_TYPE_CONNECTED_DEVICE);
            return new State(this, pairing ? "Pairing connection" : "Connecting", null);
        }, ignored -> {});
    }

    private void startPairing(Intent intent) {
        if (actorStarted || pairingOwner != null || stopped || !STATE.current(generation)) return;
        PairingForeground.Lease lease = PairingForeground.claim(intent.getStringExtra("lease"));
        if (lease == null) {
            requestStop();
            return;
        }
        pairingOwner = lease;
        try {
            if (!getSystemService(NotificationManager.class).areNotificationsEnabled()) throw new Exception("notifications unavailable");
            foreground(true);
            if (!PairingForeground.started(lease, this)) {
                requestStop();
                return;
            }
            pairingUi.post(pairingWatch);
        } catch (Exception ignored) {
            PairingForeground.destroyed(lease);
            pairingOwner = null;
            requestStop();
        }
    }

    private static String metadata(JSONObject request, String field) throws Exception {
        String value = request.getString(field);
        if (value.length() == 0 || value.length() > 1024) throw new Exception("metadata rejected");
        for (int i = 0; i < value.length(); i++) {
            if (Character.isISOControl(value.charAt(i))) throw new Exception("metadata rejected");
        }
        return value;
    }

    private static String optMetadata(JSONObject obj, String field) throws Exception {
        if (!obj.has(field) || obj.isNull(field)) return null;
        return metadata(obj, field);
    }

    private void publish(JSONObject reply) throws Exception {
        final Pending value;
        final long remainingForUpdate;
        if (reply.isNull("pending")) {
            value = null;
            remainingForUpdate = 0L;
        } else {
            JSONObject record = reply.getJSONObject("pending");
            String id = record.getString("request_id");
            java.util.UUID.fromString(id);
            String kind = record.getString("kind");
            long nowMs = System.currentTimeMillis();
            ApprovalTimeline timeline = ApprovalTimeline.fromSnapshot(record, kind, nowMs);
            long remaining = timeline.expiresUnixMs - nowMs;
            remainingForUpdate = remaining;
            boolean credential = "credential-use-v1".equals(kind);
            boolean cosign = "update-cosign-v1".equals(kind);
            boolean signing = "sign-artifact-v1".equals(kind);
            value = new Pending(id, timeline, remaining);
            value.credential = credential;
            value.cosign = cosign;
            value.signing = signing;
            if (credential) {
                JSONObject context = record.getJSONObject("credential");
                JSONObject request = context.getJSONObject("request");
                value.syntheticFixture = context.optBoolean("synthetic_fixture", false);
                value.supply = context.getBoolean("supply");
                value.providerState = context.getString("provider_state");
                if (!(value.providerState.equals("idle") || value.providerState.equals("waiting") || value.providerState.equals("failed"))) {
                    throw new Exception("provider state rejected");
                }
                long maxGrantSeconds = 0L;
                if (!value.syntheticFixture && context.has("max_grant_duration_seconds") && !context.isNull("max_grant_duration_seconds")) {
                    long rawMax = context.getLong("max_grant_duration_seconds");
                    if (rawMax < 0L || rawMax > ApprovalDuration.MAX_REMEMBER_SECONDS) {
                        throw new Exception("grant duration cap rejected");
                    }
                    maxGrantSeconds = rawMax;
                }
                value.maxGrantDurationSeconds = maxGrantSeconds;
                value.displayLabel = optMetadata(context, "display_label");
                value.callerChain = optMetadata(context, "caller_chain");
                value.app = metadata(request, "requesting_app");
                value.reference = metadata(request, "secret_ref");
                value.purpose = metadata(request, "purpose");
                value.destination = metadata(request, "destination");
                value.account = metadata(request, "account");
                if (!value.reference.startsWith("op://")) throw new Exception("reference rejected");
                if (!CredentialReleaseIdentity.allowed(this, context.optBoolean("synthetic_fixture", false))) {
                    throw new Exception("A verified release app is required for this action");
                }
            }
            if (cosign) {
                if (!CredentialReleaseIdentity.allowed(this, false)) {
                    throw new Exception("A verified release app is required for this action");
                }
                value.updateManifest = UpdateManifestPayload.fromJson(record.getJSONObject("update_manifest"));
            }
            if (signing) {
                if (!CredentialReleaseIdentity.allowed(this, false)) {
                    throw new Exception("A verified release app is required for this action");
                }
                value.signingPayload = SigningPayload.fromJson(record.getJSONObject("signing"));
            }
        }
        final boolean[] invalid = {false};
        STATE.update(generation, current -> {
            if (stopped) return null;
            Pending prior = current.pending;
            if (prior != null && value != null && prior.id.equals(value.id)) {
                boolean immutableChanged = prior.credential != value.credential
                    || prior.cosign != value.cosign
                    || prior.signing != value.signing
                    || !Objects.equals(prior.updateManifest, value.updateManifest)
                    || !Objects.equals(prior.signingPayload, value.signingPayload)
                    || prior.supply != value.supply
                    || prior.syntheticFixture != value.syntheticFixture
                    || prior.maxGrantDurationSeconds != value.maxGrantDurationSeconds
                    || !Objects.equals(prior.displayLabel, value.displayLabel)
                    || !Objects.equals(prior.callerChain, value.callerChain)
                    || !Objects.equals(prior.app, value.app)
                    || !Objects.equals(prior.reference, value.reference)
                    || !Objects.equals(prior.purpose, value.purpose)
                    || !Objects.equals(prior.destination, value.destination)
                    || !Objects.equals(prior.account, value.account);
                if (immutableChanged) {
                    invalid[0] = true;
                } else {
                    try {
                        ApprovalTimeline.validateMonotonicUpdate(prior.timeline, value.timeline);
                    } catch (Exception rejected) {
                        invalid[0] = true;
                    }
                }
                if (invalid[0]) {
                    return null;
                }
                prior.providerState = value.providerState;
                prior.extending.set(false);
                if (reply.has("accepted") && !reply.isNull("accepted") && !reply.optBoolean("accepted")) {
                    prior.submitted.set(false);
                }
                boolean extended = value.timeline.expiresUnixMs > prior.timeline.expiresUnixMs
                    || value.timeline.extensionCount > prior.timeline.extensionCount;
                if (extended) {
                    prior.timeline = value.timeline;
                    prior.deadline = SystemClock.elapsedRealtime() + remainingForUpdate;
                    return new State(this, current.status, prior);
                }
                return null;
            }
            return new State(this, current.status, value);
        }, current -> {
            if (current.pending == null) {
                notifications.clear();
            } else {
                notifications.pending(
                    current.pending.id,
                    current.pending.timeline.expiresUnixMs,
                    current.pending.deadline - SystemClock.elapsedRealtime(),
                    current.pending.signing,
                    current.pending.cosign,
                    current.pending.timeline.maxNotificationTimeoutMs()
                );
            }
        });
        if (invalid[0]) throw new Exception("preview changed");
    }

    private void run() {
        int retry = 2;
        while (!stopped && STATE.current(generation)) {
            PhoneConnection owned = null;
            try {
                owned = new PhoneConnection(this, sockets);
                connection = owned;
                if (stopped || !STATE.current(generation)) {
                    owned.close();
                    break;
                }
                status("Connected · paired desktop");
                publish(owned.hello);
                retry = 2;
                String cosignerSpki = null;
                try {
                    cosignerSpki = PhoneCosigner.spkiBase64();
                } catch (Exception ignored) {
                    /* Co-signer hardware key unavailable; credential/signing approvals continue. */
                }
                if (cosignerSpki != null && !stopped && STATE.current(generation)) {
                    publish(owned.registerCosigner(cosignerSpki));
                }
                int fastPollsRemaining = 0;
                while (!stopped && STATE.current(generation)) {
                    NotificationManager manager = getSystemService(NotificationManager.class);
                    if (!manager.areNotificationsEnabled() || manager.getNotificationChannel("approval-connection").getImportance() == NotificationManager.IMPORTANCE_NONE) {
                        status("Notifications disabled; connection stopped");
                        requestStop();
                        return;
                    }
                    State beforePoll = STATE.snapshot();
                    boolean hasActivePending = beforePoll.service == this
                        && beforePoll.pending != null
                        && beforePoll.pending.live();
                    int pollWaitMs = (fastPollsRemaining > 0 || hasActivePending)
                        ? PhoneTiming.ACTIVE_POLL_MS
                        : PhoneTiming.POLL_MS;
                    if (fastPollsRemaining > 0) fastPollsRemaining--;
                    Decision decision = decisions.poll(pollWaitMs, TimeUnit.MILLISECONDS);
                    State state = STATE.snapshot();
                    if (state.service == this && state.pending != null && !state.pending.live()) {
                        clearPending();
                    }
                    if (decision != null && decision.extend) {
                        try {
                            publish(owned.extend(decision.id));
                        } finally {
                            STATE.update(generation, current -> {
                                if (current.pending != null && current.pending.id.equals(decision.id)) {
                                    current.pending.extending.set(false);
                                }
                                return null;
                            }, ignored -> {});
                        }
                    } else if (decision != null && decision.cosign) {
                        if ("approve".equals(decision.value)) {
                            String signatureB64;
                            try {
                                signatureB64 = PhoneCosigner.signManifestBase64(decision.manifest);
                            } catch (Exception signError) {
                                STATE.update(generation, current -> {
                                    if (stopped || current.pending == null || !current.pending.id.equals(decision.id)) return null;
                                    current.pending.submitted.set(false);
                                    return new State(this, "Connected · unlock device and tap Co-Sign again", current.pending);
                                }, ignored -> {});
                                continue;
                            }
                            publish(owned.cosign(decision.id, "approve", signatureB64));
                        } else {
                            publish(owned.cosign(decision.id, decision.value, null));
                        }
                    } else if (decision != null && decision.signingSupply) {
                        boolean requestFastPoll = decision.followUpFastPoll;
                        try {
                            publish(owned.supplySigning(decision.id, decision.secret, decision.pfxBase64, decision.durationSeconds));
                        } finally {
                            decision.clear();
                        }
                        if (requestFastPoll) {
                            // Poll quickly for a few cycles so a chained Phase 4 update-cosign-v1 appears immediately.
                            fastPollsRemaining = 12;
                        }
                    } else {
                        boolean requestFastPoll = decision != null && decision.followUpFastPoll;
                        try {
                            publish(owned.exchange(
                                decision == null ? null : decision.id,
                                decision == null ? null : decision.value,
                                decision == null ? null : decision.secret,
                                decision == null ? null : decision.durationSeconds
                            ));
                        } finally {
                            if (decision != null) decision.clear();
                        }
                        if (requestFastPoll) {
                            fastPollsRemaining = 12;
                        }
                    }
                }
            } catch (Exception error) {
                if (!stopped) {
                    status("Disconnected · retrying over Tailscale"
                        + (error instanceof ConnectionFailure
                            ? " · " + ((ConnectionFailure) error).phase.name() + "/" + ((ConnectionFailure) error).category.name()
                            : " · UNAVAILABLE"));
                }
            } finally {
                if (owned != null) owned.close();
                if (connection == owned) connection = null;
                clearDecisions();
                clearPending(); // Generation gate ignores late old-actor cleanup.
            }
            if (!stopped && STATE.current(generation)) {
                try {
                    Thread.sleep(retry * 1000L);
                    retry = Math.min(30, retry * 2);
                } catch (InterruptedException ignored) {
                    break;
                }
            }
        }
    }

    @Override public void onDestroy() {
        stopped = true;
        pairingUi.removeCallbacks(pairingWatch);
        PairingForeground.Lease pairing = pairingOwner;
        pairingOwner = null;
        PairingForeground.destroyed(pairing);
        sockets.stop();
        PhoneConnection owned = connection;
        connection = null;
        if (owned != null) owned.close();
        clearDecisions();
        if (actor != null) actor.shutdownNow();
        STATE.end(generation, new State(null, "Stopped", null), () -> {
            notifications.clear();
            stopForeground(STOP_FOREGROUND_REMOVE);
        });
        super.onDestroy();
    }
}
