package dev.teamy.broker.dummy;

public final class OnePasswordHelperTest {
    private static final String SYNTHETIC_ACCOUNT = "SYNTHETIC_ACCOUNT";
    private static final String SYNTHETIC_VAULT_ID = "syntheticvaultid0000000001";
    private static final String SYNTHETIC_ITEM_ID = "syntheticitemid00000000002";

    public static void main(String[] args) {
        if (!"Teamy Service Update Signing".equals(OnePasswordHelper.itemSearchHint(
                "teamy-software / Teamy Service Update Signing (pfx_base64)",
                "op://Synthetic/ItemId/pfx_base64"))) {
            throw new AssertionError("expected extracted item title from display label");
        }
        if (!"ExampleItem".equals(OnePasswordHelper.itemSearchHint(
                null,
                "op://Synthetic/ExampleItem/token"))) {
            throw new AssertionError("expected fallback item segment from op:// ref");
        }
        if (!"Hidden (1Password account \u2014 tap Show)".equals(
                OnePasswordHelper.formatAccountValue("synthetic-account", false))) {
            throw new AssertionError("masked account mismatch");
        }
        if (!"synthetic-account".equals(
                OnePasswordHelper.formatAccountValue("synthetic-account", true))) {
            throw new AssertionError("revealed account mismatch");
        }
        String summary = OnePasswordHelper.formatReferenceSummary(
            "teamy-software / API Key (credential)",
            "op://Synthetic/Example/credential"
        );
        if (!summary.contains("teamy-software / API Key (credential)")
                || !summary.contains("op://Synthetic/Example/credential")) {
            throw new AssertionError("reference summary mismatch");
        }

        // Deep-link URI builder with strictly synthetic 26-char vault & item IDs.
        String syntheticRef = "op://" + SYNTHETIC_VAULT_ID + "/" + SYNTHETIC_ITEM_ID + "/credential";
        String expectedDefault = "onepassword://open/i?a=" + SYNTHETIC_ACCOUNT
            + "&v=" + SYNTHETIC_VAULT_ID
            + "&i=" + SYNTHETIC_ITEM_ID
            + "&h=my.1password.com";
        String actualDefault = OnePasswordHelper.buildOpenItemUri(SYNTHETIC_ACCOUNT, syntheticRef, null);
        if (!expectedDefault.equals(actualDefault)) {
            throw new AssertionError("default host deep-link mismatch: " + actualDefault);
        }
        if (!expectedDefault.equals(OnePasswordHelper.buildOpenItemUri(SYNTHETIC_ACCOUNT, syntheticRef))) {
            throw new AssertionError("two-arg default host deep-link mismatch");
        }

        // Explicit regional host and section/field paths are supported.
        String sectionedRef = "op://" + SYNTHETIC_VAULT_ID + "/" + SYNTHETIC_ITEM_ID + "/section/passphrase";
        String expectedEu = "onepassword://open/i?a=" + SYNTHETIC_ACCOUNT
            + "&v=" + SYNTHETIC_VAULT_ID
            + "&i=" + SYNTHETIC_ITEM_ID
            + "&h=my.1password.eu";
        if (!expectedEu.equals(OnePasswordHelper.buildOpenItemUri(SYNTHETIC_ACCOUNT, sectionedRef, "my.1password.eu"))) {
            throw new AssertionError("custom host deep-link mismatch");
        }

        // URL-encoding escapes special characters in account identifiers cleanly.
        String encodedAccountUri = OnePasswordHelper.buildOpenItemUri("synthetic+acct/1?x=2", syntheticRef, " ");
        String expectedEncoded = "onepassword://open/i?a=synthetic%2Bacct%2F1%3Fx%3D2"
            + "&v=" + SYNTHETIC_VAULT_ID
            + "&i=" + SYNTHETIC_ITEM_ID
            + "&h=my.1password.com";
        if (!expectedEncoded.equals(encodedAccountUri)) {
            throw new AssertionError("percent-encoding mismatch: " + encodedAccountUri);
        }

        // Human-readable vault/item names (not 26-char IDs) return null for smooth launcher fallback.
        if (OnePasswordHelper.buildOpenItemUri(SYNTHETIC_ACCOUNT, "op://Synthetic/ExampleItem/credential", null) != null) {
            throw new AssertionError("human-readable vault/item names must not produce open/i deep link");
        }
        if (OnePasswordHelper.buildOpenItemUri(SYNTHETIC_ACCOUNT, "op://" + SYNTHETIC_VAULT_ID + "/ShortItem/credential", null) != null) {
            throw new AssertionError("short item ID must return null");
        }
        if (OnePasswordHelper.buildOpenItemUri(SYNTHETIC_ACCOUNT, "op://Synthetic/" + SYNTHETIC_ITEM_ID + "/credential", null) != null) {
            throw new AssertionError("short vault ID must return null");
        }
        if (OnePasswordHelper.buildOpenItemUri(SYNTHETIC_ACCOUNT, "op://" + SYNTHETIC_VAULT_ID + "x/" + SYNTHETIC_ITEM_ID + "/credential", null) != null) {
            throw new AssertionError("27-char vault ID must return null");
        }
        if (OnePasswordHelper.buildOpenItemUri(SYNTHETIC_ACCOUNT, "op://" + SYNTHETIC_VAULT_ID + "/" + SYNTHETIC_ITEM_ID + "/", null) != null) {
            throw new AssertionError("trailing empty field must return null");
        }

        // Missing/invalid account, scheme, or host return null.
        if (OnePasswordHelper.buildOpenItemUri(null, syntheticRef, null) != null
                || OnePasswordHelper.buildOpenItemUri("   ", syntheticRef, null) != null
                || OnePasswordHelper.buildOpenItemUri("bad account", syntheticRef, null) != null
                || OnePasswordHelper.buildOpenItemUri("bad\naccount", syntheticRef, null) != null) {
            throw new AssertionError("invalid account must return null");
        }
        if (OnePasswordHelper.buildOpenItemUri(SYNTHETIC_ACCOUNT, "https://example.invalid/a/b", null) != null
                || OnePasswordHelper.buildOpenItemUri(SYNTHETIC_ACCOUNT, null, null) != null) {
            throw new AssertionError("non-op:// reference must return null");
        }
        if (OnePasswordHelper.buildOpenItemUri(SYNTHETIC_ACCOUNT, syntheticRef, "https://my.1password.com") != null
                || OnePasswordHelper.buildOpenItemUri(SYNTHETIC_ACCOUNT, syntheticRef, "my.1password.com/evil") != null
                || OnePasswordHelper.buildOpenItemUri(SYNTHETIC_ACCOUNT, syntheticRef, "localhost") != null
                || OnePasswordHelper.buildOpenItemUri(SYNTHETIC_ACCOUNT, syntheticRef, "bad..host.com") != null) {
            throw new AssertionError("invalid account host must return null");
        }

        // One-tap Copy Name & Open 1P helper labels and toast copy.
        if (!"Copy Name & Open 1P".equals(OnePasswordHelper.openButtonLabel("Example Signing Key"))) {
            throw new AssertionError("expected Copy Name & Open 1P label when hint present");
        }
        if (!"Open 1Password".equals(OnePasswordHelper.openButtonLabel("  "))
                || !"Open 1Password".equals(OnePasswordHelper.openButtonLabel(null))) {
            throw new AssertionError("expected Open 1Password label when hint absent");
        }
        if (!"Copied 'Example Signing Key' \u2014 opening 1Password".equals(
                OnePasswordHelper.copiedAndOpeningToast("Example Signing Key"))) {
            throw new AssertionError("copied-and-opening toast mismatch");
        }
        if (OnePasswordHelper.copiedAndOpeningToast("") != null
                || OnePasswordHelper.copiedAndOpeningToast(null) != null) {
            throw new AssertionError("empty hint toast must be null");
        }

        System.out.println("OnePasswordHelperTest passed");
    }
}
