package dev.teamy.broker.dummy;

import java.nio.charset.StandardCharsets;
import java.util.Arrays;

public final class SigningSupplyInputTest {
    private static void expectFail(CharSequence pass, CharSequence pfx, boolean requirePfx, String label) {
        try (SigningSupplyInput ignored = new SigningSupplyInput(pass, pfx, requirePfx)) {
            throw new AssertionError("expected failure for: " + label);
        } catch (AssertionError failure) {
            throw failure;
        } catch (Exception expected) {
            // Expected
        }
    }

    public static void main(String[] args) throws Exception {
        // Cached PFX path: passphrase only
        try (SigningSupplyInput input = new SigningSupplyInput("synthetic-passphrase", null, false)) {
            if (input.toString().contains("synthetic-passphrase")) {
                throw new AssertionError("toString leaked passphrase");
            }
            byte[] pass = input.takePassphrase();
            byte[] pfx = input.takePfxBase64();
            if (!Arrays.equals(pass, "synthetic-passphrase".getBytes(StandardCharsets.UTF_8)) || pfx != null) {
                throw new AssertionError("passphrase-only capture mismatch");
            }
            Arrays.fill(pass, (byte) 0);
        }

        // Uncached PFX path: requires both passphrase and PFX base64 up to 24 KiB
        StringBuilder largePfx = new StringBuilder(16384);
        for (int i = 0; i < 4096; i++) {
            largePfx.append("AQID");
        }
        try (SigningSupplyInput input = new SigningSupplyInput("synthetic-pass", largePfx, true)) {
            byte[] pfx = input.takePfxBase64();
            if (pfx == null || pfx.length != 16384) {
                throw new AssertionError("16 KiB PFX base64 must be accepted");
            }
            Arrays.fill(pfx, (byte) 0);
        }

        // Reject empty passphrase, missing required PFX, oversized passphrase (>4096), oversized PFX (>24576)
        expectFail("", null, false, "empty passphrase");
        expectFail("synthetic-pass", "", true, "missing required PFX");
        StringBuilder overPass = new StringBuilder(SigningSupplyInput.MAX_PASSPHRASE_BYTES + 1);
        for (int i = 0; i <= SigningSupplyInput.MAX_PASSPHRASE_BYTES; i++) overPass.append('x');
        expectFail(overPass, null, false, "oversized passphrase");

        StringBuilder overPfx = new StringBuilder(SigningSupplyInput.MAX_PFX_BASE64_BYTES + 1);
        for (int i = 0; i <= SigningSupplyInput.MAX_PFX_BASE64_BYTES; i++) overPfx.append('A');
        expectFail("synthetic-pass", overPfx, true, "oversized PFX");

        System.out.println("SigningSupplyInputTest passed");
    }
}
