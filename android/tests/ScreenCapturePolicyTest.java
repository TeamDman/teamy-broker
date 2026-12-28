package dev.teamy.broker.dummy;

public final class ScreenCapturePolicyTest {
    private static void assertEqual(boolean actual, boolean expected, String label) {
        if (actual != expected) {
            throw new AssertionError(label + ": expected " + expected + " but got " + actual);
        }
    }

    public static void main(String[] args) {
        // Default idle / status / masked approval-preview screen -> FLAG_SECURE OFF.
        assertEqual(
            ScreenCapturePolicy.shouldBlockScreenshots(false, false, false, false, false),
            false,
            "idle and masked approval screens should allow screenshots"
        );

        // Each sensitive trigger independently engages FLAG_SECURE.
        assertEqual(
            ScreenCapturePolicy.shouldBlockScreenshots(false, true, false, false, false),
            true,
            "non-empty secret/passphrase input must block screenshots"
        );
        assertEqual(
            ScreenCapturePolicy.shouldBlockScreenshots(false, false, true, false, false),
            true,
            "unmasked secret input must block screenshots"
        );
        assertEqual(
            ScreenCapturePolicy.shouldBlockScreenshots(false, false, false, true, false),
            true,
            "non-empty PFX Base64 input must block screenshots"
        );
        assertEqual(
            ScreenCapturePolicy.shouldBlockScreenshots(false, false, false, false, true),
            true,
            "revealed account ID must block screenshots"
        );

        // User opt-in "Block screenshots everywhere" keeps FLAG_SECURE ON even when idle.
        assertEqual(
            ScreenCapturePolicy.shouldBlockScreenshots(true, false, false, false, false),
            true,
            "alwaysBlockEverywhere must block screenshots on every screen"
        );

        // Status badges and descriptions stay non-empty and reflect state cleanly.
        if (!ScreenCapturePolicy.statusBadge(false, false).contains("SCOPED")) {
            throw new AssertionError("expected scoped badge when idle");
        }
        if (!ScreenCapturePolicy.statusBadge(true, false).contains("PROTECTED")) {
            throw new AssertionError("expected protected badge when sensitive data visible");
        }
        if (!ScreenCapturePolicy.statusBadge(true, true).contains("EVERYWHERE")) {
            throw new AssertionError("expected everywhere badge when always locked");
        }

        System.out.println("ScreenCapturePolicyTest passed");
    }
}
