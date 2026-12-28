package dev.teamy.broker.dummy;

import java.util.TimeZone;
import org.json.JSONObject;

public final class ApprovalTimelineTest {
    private static JSONObject snapshot(
        String kind,
        String payloadKey,
        long startedMs,
        long expiresMs,
        int extCount,
        long extAddedSecs
    ) throws Exception {
        JSONObject obj = new JSONObject()
            .put("kind", kind)
            .put("request_id", "11111111-1111-4111-8111-111111111111")
            .put("started_unix_ms", startedMs)
            .put("expires_unix_ms", expiresMs)
            .put("extension_count", extCount)
            .put("extension_added_secs", extAddedSecs);
        if (payloadKey != null) {
            obj.put(payloadKey, new JSONObject());
        }
        return obj;
    }

    private static void expectReject(JSONObject candidate, String kind, long nowMs, String label) {
        try {
            ApprovalTimeline.fromSnapshot(candidate, kind, nowMs);
            throw new AssertionError("expected rejection for: " + label);
        } catch (AssertionError failure) {
            throw failure;
        } catch (Exception expected) {
            // Expected
        }
    }

    private static void expectRejectUpdate(ApprovalTimeline prior, ApprovalTimeline next, String label) {
        try {
            ApprovalTimeline.validateMonotonicUpdate(prior, next);
            throw new AssertionError("expected update rejection for: " + label);
        } catch (AssertionError failure) {
            throw failure;
        } catch (Exception expected) {
            // Expected
        }
    }

    public static void main(String[] args) throws Exception {
        // 2026-12-28 22:27:01 UTC == 17:27:01 UTC-5
        long started = 1_798_496_821_000L;
        long now = started + 42_000L;

        // 1. Parse unextended Tier 1 signing snapshot (180s window) and format elapsed/countdown.
        ApprovalTimeline initial = ApprovalTimeline.fromSnapshot(
            snapshot("sign-artifact-v1", "signing", started, started + 180_000L, 0, 0L),
            "sign-artifact-v1",
            now
        );
        if (!initial.canExtend() || initial.wasExtended()) {
            throw new AssertionError("initial signing timeline flags mismatch");
        }
        if (initial.formatExtensionLabel() != null) {
            throw new AssertionError("unextended request should not have extension label");
        }
        String startedLine = initial.formatStartedAndElapsed(now, TimeZone.getTimeZone("GMT-5"));
        if (!"Started 17:27:01 \u00b7 42s ago".equals(startedLine)) {
            throw new AssertionError("unexpected started/elapsed format: " + startedLine);
        }
        String left = ApprovalTimeline.formatRemainingSeconds(138_000L);
        if (!"138s left".equals(left)) {
            throw new AssertionError("unexpected countdown format: " + left);
        }

        // 2. Monotonic +90s extension (3 x +30s) accepted and formatted cleanly.
        ApprovalTimeline ext3 = ApprovalTimeline.fromSnapshot(
            snapshot("sign-artifact-v1", "signing", started, started + 270_000L, 3, 90L),
            "sign-artifact-v1",
            now
        );
        ApprovalTimeline.validateMonotonicUpdate(initial, ext3);
        if (!ext3.canExtend() || !ext3.wasExtended()) {
            throw new AssertionError("extended timeline should remain extendable below 300s");
        }
        String extLabel = ext3.formatExtensionLabel();
        if (!"+90s added (3\u00d7 +30s)".equals(extLabel)) {
            throw new AssertionError("unexpected extension label: " + extLabel);
        }

        // 3. Reached 300s cap -> canExtend becomes false.
        ApprovalTimeline capped = ApprovalTimeline.fromSnapshot(
            snapshot("sign-artifact-v1", "signing", started, started + 300_000L, 4, 120L),
            "sign-artifact-v1",
            now
        );
        ApprovalTimeline.validateMonotonicUpdate(ext3, capped);
        if (capped.canExtend()) {
            throw new AssertionError("timeline at 300s ceiling must report canExtend == false");
        }

        // 4. Preview (6 keys) and cosign (7 keys, fixed 60s) parse properly.
        ApprovalTimeline preview = ApprovalTimeline.fromSnapshot(
            snapshot("no-vault-preview-v1", null, started, started + 60_000L, 0, 0L),
            "no-vault-preview-v1",
            now
        );
        if (!preview.canExtend()) {
            throw new AssertionError("preview should be extendable");
        }
        ApprovalTimeline cosign = ApprovalTimeline.fromSnapshot(
            snapshot("update-cosign-v1", "update_manifest", started, started + 60_000L, 0, 0L),
            "update-cosign-v1",
            now
        );
        if (cosign.canExtend()) {
            throw new AssertionError("cosign must remain fixed 60s non-extendable");
        }

        // 5. Clock skew clamping: if phone clock is slightly behind server, elapsed clamps to 0s.
        String zeroElapsed = initial.formatStartedAndElapsed(started - 1_500L, TimeZone.getTimeZone("GMT-5"));
        if (!"Started 17:27:01 \u00b7 0s ago".equals(zeroElapsed)) {
            throw new AssertionError("negative clock skew should clamp to 0s ago: " + zeroElapsed);
        }

        // 6. Strict rejection cases.
        expectReject(
            snapshot("credential-use-v1", "credential", started, started + 301_000L, 1, 30L),
            "credential-use-v1",
            now,
            "total window > 300s"
        );
        expectReject(
            snapshot("update-cosign-v1", "update_manifest", started, started + 60_000L, 1, 30L),
            "update-cosign-v1",
            now,
            "extension on cosign"
        );
        expectReject(
            snapshot("credential-use-v1", "credential", started, started + 90_000L, 1, 0L),
            "credential-use-v1",
            now,
            "count > 0 with 0 added secs"
        );
        expectReject(
            snapshot("credential-use-v1", "credential", started, started + 90_000L, 0, 30L),
            "credential-use-v1",
            now,
            "count == 0 with non-zero added secs"
        );
        expectReject(
            snapshot("no-vault-preview-v1", null, started, started + 60_000L, 0, 0L).put("extra", 1),
            "no-vault-preview-v1",
            now,
            "unexpected extra key"
        );
        expectReject(
            snapshot("credential-use-v1", "credential", started, started + 60_000L, 0, 0L).put("extension_count", "1"),
            "credential-use-v1",
            now,
            "string coerced extension_count"
        );
        expectReject(
            snapshot("credential-use-v1", "credential", started, now - 1L, 0, 0L),
            "credential-use-v1",
            now,
            "already expired"
        );

        // 7. Reject non-monotonic or uncounted updates.
        expectRejectUpdate(ext3, initial, "backwards deadline");
        ApprovalTimeline uncountedDrift = ApprovalTimeline.fromSnapshot(
            snapshot("sign-artifact-v1", "signing", started, started + 210_000L, 0, 0L),
            "sign-artifact-v1",
            now
        );
        expectRejectUpdate(initial, uncountedDrift, "uncounted expiry drift");
        ApprovalTimeline shiftedStart = ApprovalTimeline.fromSnapshot(
            snapshot("sign-artifact-v1", "signing", started + 1_000L, started + 210_000L, 1, 30L),
            "sign-artifact-v1",
            now
        );
        expectRejectUpdate(initial, shiftedStart, "mutated started_unix_ms");

        System.out.println("ApprovalTimelineTest passed");
    }
}
