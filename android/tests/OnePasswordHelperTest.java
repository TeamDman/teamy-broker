package dev.teamy.broker.dummy;

public final class OnePasswordHelperTest {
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
        if (!"Hidden (1Password account — tap Show)".equals(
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
        System.out.println("OnePasswordHelperTest passed");
    }
}
