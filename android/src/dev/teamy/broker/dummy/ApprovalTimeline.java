package dev.teamy.broker.dummy;

import java.text.SimpleDateFormat;
import java.util.Date;
import java.util.Iterator;
import java.util.Locale;
import java.util.TimeZone;
import org.json.JSONObject;

/**
 * Validated authoritative server-owned timeline for an active approval request.
 *
 * Parses and bounds `started_unix_ms`, `expires_unix_ms`, `extension_count`, and
 * `extension_added_secs`, enforces monotonic server extensions up to the 300s cap, and formats
 * consistent elapsed/countdown/extension labels matching the desktop dialog.
 */
final class ApprovalTimeline {
    static final long STANDARD_MAX_LIFETIME_MS = 300_000L;
    static final long COSIGN_MAX_LIFETIME_MS = 60_000L;
    static final long CLOCK_SKEW_GRACE_MS = 5_000L;
    static final long EXTENSION_STEP_SECONDS = 30L;
    private static final long MAX_EXTENSION_SECONDS = STANDARD_MAX_LIFETIME_MS / 1000L;
    private static final int MAX_EXTENSION_COUNT = 64;

    final long startedUnixMs;
    final long expiresUnixMs;
    final int extensionCount;
    final long extensionAddedSecs;
    final boolean extendable;

    private ApprovalTimeline(
        long startedUnixMs,
        long expiresUnixMs,
        int extensionCount,
        long extensionAddedSecs,
        boolean extendable
    ) {
        this.startedUnixMs = startedUnixMs;
        this.expiresUnixMs = expiresUnixMs;
        this.extensionCount = extensionCount;
        this.extensionAddedSecs = extensionAddedSecs;
        this.extendable = extendable;
    }

    static ApprovalTimeline fromSnapshot(JSONObject record, String kind, long nowMs) throws Exception {
        if (record == null || kind == null) {
            throw new Exception("approval metadata rejected");
        }
        String payloadKey;
        boolean extendable;
        if ("no-vault-preview-v1".equals(kind)) {
            payloadKey = null;
            extendable = true;
        } else if ("credential-use-v1".equals(kind)) {
            payloadKey = "credential";
            extendable = true;
        } else if ("sign-artifact-v1".equals(kind)) {
            payloadKey = "signing";
            extendable = true;
        } else if ("update-cosign-v1".equals(kind)) {
            payloadKey = "update_manifest";
            extendable = false;
        } else {
            throw new Exception("approval metadata rejected");
        }

        validateAllowedKeys(record, payloadKey);

        long startedUnixMs = requireIntegral(record, "started_unix_ms");
        long expiresUnixMs = requireIntegral(record, "expires_unix_ms");
        long rawCount = requireIntegral(record, "extension_count");
        long extensionAddedSecs = requireIntegral(record, "extension_added_secs");

        if (startedUnixMs <= 0L || expiresUnixMs <= startedUnixMs) {
            throw new Exception("approval timeline bounds rejected");
        }
        if (rawCount < 0L || rawCount > MAX_EXTENSION_COUNT) {
            throw new Exception("approval extension count rejected");
        }
        if (extensionAddedSecs < 0L || extensionAddedSecs > MAX_EXTENSION_SECONDS) {
            throw new Exception("approval extension duration rejected");
        }
        int extensionCount = (int) rawCount;
        if (!extendable && (extensionCount != 0 || extensionAddedSecs != 0L)) {
            throw new Exception("unexpected extension on fixed deadline");
        }
        if ((extensionCount == 0 && extensionAddedSecs != 0L)
            || (extensionCount > 0 && extensionAddedSecs == 0L)) {
            throw new Exception("inconsistent approval extension counters");
        }

        long maxLifetimeMs = extendable ? STANDARD_MAX_LIFETIME_MS : COSIGN_MAX_LIFETIME_MS;
        long totalWindowMs = expiresUnixMs - startedUnixMs;
        long remainingMs = expiresUnixMs - nowMs;
        if (totalWindowMs <= 0L
            || totalWindowMs > maxLifetimeMs
            || remainingMs <= 0L
            || remainingMs > maxLifetimeMs + CLOCK_SKEW_GRACE_MS) {
            throw new Exception("approval deadline window rejected");
        }

        return new ApprovalTimeline(
            startedUnixMs,
            expiresUnixMs,
            extensionCount,
            extensionAddedSecs,
            extendable
        );
    }

    static void validateMonotonicUpdate(ApprovalTimeline prior, ApprovalTimeline next) throws Exception {
        if (prior == null || next == null) {
            throw new Exception("timeline missing");
        }
        if (prior.startedUnixMs != next.startedUnixMs || prior.extendable != next.extendable) {
            throw new Exception("preview changed");
        }
        if (!prior.extendable) {
            if (next.expiresUnixMs != prior.expiresUnixMs
                || next.extensionCount != 0
                || next.extensionAddedSecs != 0L) {
                throw new Exception("preview changed");
            }
            return;
        }
        if (next.expiresUnixMs < prior.expiresUnixMs
            || next.extensionCount < prior.extensionCount
            || next.extensionAddedSecs < prior.extensionAddedSecs) {
            throw new Exception("preview changed");
        }
        if (next.extensionCount == prior.extensionCount) {
            if (next.expiresUnixMs != prior.expiresUnixMs
                || next.extensionAddedSecs != prior.extensionAddedSecs) {
                throw new Exception("preview changed");
            }
        } else {
            if (next.expiresUnixMs <= prior.expiresUnixMs
                || next.extensionAddedSecs <= prior.extensionAddedSecs) {
                throw new Exception("preview changed");
            }
        }
    }

    boolean canExtend() {
        return extendable && (expiresUnixMs - startedUnixMs) < STANDARD_MAX_LIFETIME_MS;
    }

    boolean wasExtended() {
        return extensionCount > 0 && extensionAddedSecs > 0L;
    }

    long maxNotificationTimeoutMs() {
        return (extendable ? STANDARD_MAX_LIFETIME_MS : COSIGN_MAX_LIFETIME_MS) + CLOCK_SKEW_GRACE_MS;
    }

    long elapsedSecondsAt(long nowMs) {
        return Math.max(0L, (nowMs - startedUnixMs) / 1000L);
    }

    String formatStartedAndElapsed(long nowMs) {
        return formatStartedAndElapsed(nowMs, TimeZone.getDefault());
    }

    String formatStartedAndElapsed(long nowMs, TimeZone timeZone) {
        SimpleDateFormat fmt = new SimpleDateFormat("HH:mm:ss", Locale.US);
        fmt.setTimeZone(timeZone != null ? timeZone : TimeZone.getDefault());
        String clock = fmt.format(new Date(startedUnixMs));
        return "Started " + clock + " \u00b7 " + elapsedSecondsAt(nowMs) + "s ago";
    }

    static String formatRemainingSeconds(long remainingMs) {
        long secs = Math.max(0L, (remainingMs + 999L) / 1000L);
        return secs + "s left";
    }

    String formatExtensionLabel() {
        if (!wasExtended()) {
            return null;
        }
        long expected = extensionCount * EXTENSION_STEP_SECONDS;
        if (extensionAddedSecs == expected) {
            return "+" + extensionAddedSecs + "s added (" + extensionCount + "\u00d7 +30s)";
        }
        return "+" + extensionAddedSecs + "s added (" + extensionCount + "\u00d7)";
    }

    private static void validateAllowedKeys(JSONObject record, String payloadKey) throws Exception {
        int expectedCount = payloadKey == null ? 6 : 7;
        if (record.length() != expectedCount) {
            throw new Exception("approval metadata rejected");
        }
        if (payloadKey != null && (!record.has(payloadKey) || record.isNull(payloadKey))) {
            throw new Exception("approval metadata rejected");
        }
        Iterator<String> keys = record.keys();
        while (keys.hasNext()) {
            String key = keys.next();
            boolean allowed = "kind".equals(key)
                || "request_id".equals(key)
                || "started_unix_ms".equals(key)
                || "expires_unix_ms".equals(key)
                || "extension_count".equals(key)
                || "extension_added_secs".equals(key)
                || (payloadKey != null && payloadKey.equals(key));
            if (!allowed) {
                throw new Exception("approval metadata rejected");
            }
        }
    }

    private static long requireIntegral(JSONObject json, String key) throws Exception {
        if (!json.has(key) || json.isNull(key)) {
            throw new Exception("missing approval timing field: " + key);
        }
        Object raw = json.get(key);
        if (raw instanceof Integer) {
            return ((Integer) raw).longValue();
        }
        if (raw instanceof Long) {
            return ((Long) raw).longValue();
        }
        throw new Exception("invalid approval timing field: " + key);
    }

    @Override
    public String toString() {
        return "ApprovalTimeline([timing])";
    }
}
