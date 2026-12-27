package dev.teamy.broker.dummy;

public final class CosignerKeyPolicyTest {
    private static void check(boolean condition, String message) {
        if (!condition) {
            throw new AssertionError(message);
        }
    }

    interface Action {
        void run() throws Exception;
    }

    private static void rejects(Action action, String label) throws Exception {
        try {
            action.run();
        } catch (Exception expected) {
            return;
        }
        throw new AssertionError("Expected rejection: " + label);
    }

    public static void main(String[] args) throws Exception {
        check(
            !CosignerKeyPolicy.ALIAS.equals(PhoneKeyPolicy.TLS)
                && !CosignerKeyPolicy.ALIAS.equals(PhoneKeyPolicy.LEGACY),
            "co-signer alias must stay isolated from TLS and legacy aliases"
        );
        CosignerKeyPolicy.alias(CosignerKeyPolicy.ALIAS);
        rejects(() -> CosignerKeyPolicy.alias(null), "null alias");
        rejects(() -> CosignerKeyPolicy.alias(PhoneKeyPolicy.TLS), "TLS alias");
        rejects(() -> CosignerKeyPolicy.alias(PhoneKeyPolicy.LEGACY), "legacy alias");
        rejects(() -> CosignerKeyPolicy.alias("arbitrary-alias"), "arbitrary alias");

        String[] digests = CosignerKeyPolicy.digests();
        check(digests.length == 1 && "SHA-256".equals(digests[0]), "digests must be strictly SHA-256");
        digests[0] = "NONE";
        check("SHA-256".equals(CosignerKeyPolicy.digests()[0]), "digests array must be defensive copy");

        CosignerKeyPolicy.require(true, CosignerKeyPolicy.digests());
        CosignerKeyPolicy.require(true, new String[]{"SHA-256", "SHA-384"});
        rejects(() -> CosignerKeyPolicy.require(false, CosignerKeyPolicy.digests()), "non-hardware key");
        rejects(() -> CosignerKeyPolicy.require(true, null), "null digests");
        rejects(() -> CosignerKeyPolicy.require(true, new String[0]), "empty digests");
        rejects(() -> CosignerKeyPolicy.require(true, new String[]{"NONE"}), "NONE only");
        rejects(() -> CosignerKeyPolicy.require(true, new String[]{"NONE", "SHA-256"}), "NONE alongside SHA-256");
        rejects(() -> CosignerKeyPolicy.require(true, new String[]{"SHA-512"}), "missing SHA-256");

        String hex = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        String formatted = CosignerKeyPolicy.formatFingerprint(hex);
        check(
            formatted.equals(
                "0123 4567 89AB CDEF\n"
                    + "0123 4567 89AB CDEF\n"
                    + "0123 4567 89AB CDEF\n"
                    + "0123 4567 89AB CDEF"
            ),
            "formatted fingerprint mismatch: " + formatted
        );
        rejects(() -> CosignerKeyPolicy.formatFingerprint("short"), "short fingerprint");
        rejects(
            () -> CosignerKeyPolicy.formatFingerprint("zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz"),
            "non-hex fingerprint"
        );

        System.out.println("CosignerKeyPolicyTest passed");
    }
}
