package dev.teamy.broker.dummy;

/**
 * Pure policy deciding when Android `WindowManager.LayoutParams.FLAG_SECURE` must be applied.
 *
 * Screenshots stay allowed on idle, status, and standard masked approval screens so operators can
 * document workflows, and engage automatically the instant any secret/passphrase/PFX text field
 * holds input or is unmasked, an account ID is revealed, or the operator opts into blocking
 * screenshots everywhere.
 */
final class ScreenCapturePolicy {
    static final String PREFS_NAME = "broker_display_preferences";
    static final String KEY_ALWAYS_SECURE = "block_screenshots_everywhere";

    private ScreenCapturePolicy() {}

    static boolean shouldBlockScreenshots(
        boolean alwaysBlockEverywhere,
        boolean secretInputNonEmpty,
        boolean secretInputUnmasked,
        boolean pfxInputNonEmpty,
        boolean accountRevealed
    ) {
        return alwaysBlockEverywhere
            || secretInputNonEmpty
            || secretInputUnmasked
            || pfxInputNonEmpty
            || accountRevealed;
    }

    static String statusBadge(boolean currentlyBlocking, boolean alwaysBlockEverywhere) {
        if (alwaysBlockEverywhere) {
            return "SCREENSHOTS BLOCKED EVERYWHERE";
        }
        return currentlyBlocking
            ? "SCREEN PROTECTED · SENSITIVE DATA"
            : "SCOPED SCREEN PROTECTION";
    }

    static String statusDescription(boolean currentlyBlocking, boolean alwaysBlockEverywhere) {
        if (alwaysBlockEverywhere) {
            return "FLAG_SECURE is locked ON across every screen in this app.";
        }
        if (currentlyBlocking) {
            return "FLAG_SECURE is temporarily ON because a secret, PFX input, or unmasked account ID is visible.";
        }
        return "Screenshots are allowed on idle, status, and masked approval screens, and block automatically whenever secret input or an unmasked account is shown.";
    }
}
