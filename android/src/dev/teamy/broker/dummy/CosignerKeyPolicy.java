package dev.teamy.broker.dummy;

import java.util.Locale;

/** Dedicated hardware ECDSA P-256 update co-signer key policy, isolated from TLS transport keys. */
final class CosignerKeyPolicy {
    static final String ALIAS = "teamy-update-cosigner-p256-v1";

    static String[] digests() {
        return new String[]{"SHA-256"};
    }

    static void require(boolean hardware, String[] authorized) throws Exception {
        if (!hardware || authorized == null) {
            throw new Exception("Co-signer key policy rejected");
        }
        boolean sha256 = false;
        boolean raw = false;
        for (String value : authorized) {
            sha256 |= "SHA-256".equals(value);
            raw |= "NONE".equals(value);
        }
        if (!sha256 || raw) {
            throw new Exception("Co-signer key policy rejected");
        }
    }

    static void alias(String alias) throws Exception {
        if (!ALIAS.equals(alias)) {
            throw new Exception("Co-signer key alias rejected");
        }
    }

    static String formatFingerprint(String hex) throws Exception {
        if (hex == null || hex.length() != 64) {
            throw new Exception("Co-signer fingerprint rejected");
        }
        for (int i = 0; i < hex.length(); i++) {
            char ch = hex.charAt(i);
            boolean isHex = (ch >= '0' && ch <= '9')
                || (ch >= 'a' && ch <= 'f')
                || (ch >= 'A' && ch <= 'F');
            if (!isHex) {
                throw new Exception("Co-signer fingerprint rejected");
            }
        }
        String upper = hex.toUpperCase(Locale.ROOT);
        StringBuilder out = new StringBuilder(80);
        for (int i = 0; i < 64; i += 4) {
            if (i > 0) {
                out.append((i % 16 == 0) ? '\n' : ' ');
            }
            out.append(upper, i, i + 4);
        }
        return out.toString();
    }
}
