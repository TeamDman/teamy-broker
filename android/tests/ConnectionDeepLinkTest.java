package dev.teamy.broker.dummy;

public final class ConnectionDeepLinkTest {
    public static void main(String[] args) throws Exception {
        String desktop = String.join(".", "100", "64", "0", "1");
        String phone = String.join(".", "100", "64", "0", "2");
        String valid = PhoneConnectionString.PREFIX
            + "desktop=" + desktop
            + "&phone=" + phone
            + "&desktop_node=desktop-test&phone_node=phone-test";

        // Non-deep-link URIs are ignored cleanly.
        assertAction(ConnectionDeepLink.evaluate(null, false, false), ConnectionDeepLink.Action.IGNORE);
        assertAction(ConnectionDeepLink.evaluate("", false, false), ConnectionDeepLink.Action.IGNORE);
        assertAction(
            ConnectionDeepLink.evaluate("https://example.invalid/connect", false, false),
            ConnectionDeepLink.Action.IGNORE
        );

        // Valid URI when unpaired and idle applies cleanly.
        ConnectionDeepLink.Decision apply = ConnectionDeepLink.evaluate(valid, false, false);
        assertAction(apply, ConnectionDeepLink.Action.APPLY);
        if (apply.config == null) {
            throw new AssertionError("expected parsed config on APPLY");
        }
        PrivatePhoneConfig expected = new PrivatePhoneConfig(desktop, phone, "desktop-test", "phone-test");
        if (!apply.config.samePeer(expected)) {
            throw new AssertionError("parsed deep-link config mismatch");
        }
        if (!ConnectionDeepLink.FEEDBACK_APPLIED.equals(apply.message)) {
            throw new AssertionError("unexpected applied feedback message");
        }

        // Valid URI when already paired never overwrites paired config.
        ConnectionDeepLink.Decision paired = ConnectionDeepLink.evaluate(valid, true, false);
        assertAction(paired, ConnectionDeepLink.Action.ALREADY_PAIRED);
        if (paired.config != null) {
            throw new AssertionError("already-paired decision must not expose config for overwrite");
        }
        if (!ConnectionDeepLink.FEEDBACK_ALREADY_PAIRED.equals(paired.message)) {
            throw new AssertionError("unexpected already-paired warning message");
        }

        // Valid URI while pairing/service is active is blocked cleanly.
        ConnectionDeepLink.Decision busy = ConnectionDeepLink.evaluate(valid, false, true);
        assertAction(busy, ConnectionDeepLink.Action.BUSY);
        if (busy.config != null) {
            throw new AssertionError("busy decision must not apply config");
        }

        // Malformed teamy-broker-connect:// links are rejected without leaking inputs.
        for (String malformed : new String[]{
            "teamy-broker-connect://v2?desktop=" + desktop + "&phone=" + phone + "&desktop_node=a&phone_node=b",
            "teamy-broker-connect://v1?desktop=127.0.0.1&phone=" + phone + "&desktop_node=a&phone_node=b",
            "teamy-broker-connect://v1?desktop=" + desktop,
            valid + "#fragment",
            "teamy-broker-connect://"
        }) {
            ConnectionDeepLink.Decision rejectedUnpaired = ConnectionDeepLink.evaluate(malformed, false, false);
            assertAction(rejectedUnpaired, ConnectionDeepLink.Action.REJECTED);
            if (rejectedUnpaired.config != null) {
                throw new AssertionError("rejected deep link must not carry config");
            }
            if (rejectedUnpaired.message.contains(desktop) || rejectedUnpaired.message.contains("desktop-test")) {
                throw new AssertionError("rejected feedback leaked private input");
            }
            ConnectionDeepLink.Decision rejectedPaired = ConnectionDeepLink.evaluate(malformed, true, false);
            assertAction(rejectedPaired, ConnectionDeepLink.Action.REJECTED);
        }

        // Auto-clear stale non-error pairing feedback once connected or running.
        String enrolledMsg = "Paired successfully \u2713 Tap Start Approval Connection above.";
        if (!ConnectionDeepLink.shouldClearPairingFeedback(true, true, true, false, enrolledMsg)) {
            throw new AssertionError("expected feedback clear when paired and connected");
        }
        if (!ConnectionDeepLink.shouldClearPairingFeedback(true, false, true, false, enrolledMsg)) {
            throw new AssertionError("expected feedback clear when paired and service running");
        }
        if (ConnectionDeepLink.shouldClearPairingFeedback(true, false, false, false, enrolledMsg)) {
            throw new AssertionError("must keep feedback while paired but disconnected/stopped");
        }
        if (ConnectionDeepLink.shouldClearPairingFeedback(true, true, true, true, "Pairing failed")) {
            throw new AssertionError("must not auto-clear error feedback");
        }
        if (ConnectionDeepLink.shouldClearPairingFeedback(false, false, false, false, enrolledMsg)) {
            throw new AssertionError("must not clear feedback when unpaired");
        }
        if (ConnectionDeepLink.shouldClearPairingFeedback(true, true, true, false, "")) {
            throw new AssertionError("empty feedback should return false");
        }
    }

    private static void assertAction(
        ConnectionDeepLink.Decision decision,
        ConnectionDeepLink.Action expected
    ) {
        if (decision == null || decision.action != expected) {
            throw new AssertionError("expected " + expected + ", got " + (decision == null ? "null" : decision.action));
        }
    }
}
