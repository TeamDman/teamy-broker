package dev.teamy.broker.dummy;

import java.nio.charset.StandardCharsets;

/**
 * Pure helper for 1Password Android deep-link URIs, human-readable item search hints,
 * and masked account display.
 */
final class OnePasswordHelper {
    static final String ANDROID_PRIMARY_PACKAGE = "com.onepassword.android";
    static final String[] ANDROID_PACKAGE_CANDIDATES = {
        ANDROID_PRIMARY_PACKAGE,
        "com.agilebits.onepassword"
    };
    static final String DEFAULT_ACCOUNT_HOST = "my.1password.com";
    static final int ONE_PASSWORD_ID_LENGTH = 26;

    private static final char[] HEX = "0123456789ABCDEF".toCharArray();

    private OnePasswordHelper() {}

    /**
     * Builds the native Android 1Password 8 deep-link URI
     * ({@code onepassword://open/i?a=...&v=...&i=...&h=my.1password.com}) when a non-empty account
     * identifier, a 26-character vault ID, and a 26-character item ID are present in
     * {@code opReference}. Returns {@code null} when inputs use human-readable names or are invalid.
     */
    static String buildOpenItemUri(String account, String opReference, String accountHost) {
        if (account == null) {
            return null;
        }
        String trimmedAccount = account.trim();
        if (trimmedAccount.isEmpty() || containsControlOrWhitespace(trimmedAccount)) {
            return null;
        }
        if (opReference == null || !opReference.startsWith("op://")) {
            return null;
        }
        String rest = opReference.substring(5);
        String[] parts = rest.split("/", 3);
        if (parts.length < 2) {
            return null;
        }
        String vaultId = parts[0];
        String itemId = parts[1];
        if (!isOnePasswordId(vaultId) || !isOnePasswordId(itemId)) {
            return null;
        }
        if (parts.length == 3 && parts[2].trim().isEmpty()) {
            return null;
        }
        String host = (accountHost == null || accountHost.trim().isEmpty())
            ? DEFAULT_ACCOUNT_HOST
            : accountHost.trim();
        if (!isValidHost(host)) {
            return null;
        }
        return "onepassword://open/i?a=" + percentEncode(trimmedAccount)
            + "&v=" + percentEncode(vaultId)
            + "&i=" + percentEncode(itemId)
            + "&h=" + percentEncode(host);
    }

    /** Convenience overload defaulting {@code accountHost} to {@link #DEFAULT_ACCOUNT_HOST}. */
    static String buildOpenItemUri(String account, String opReference) {
        return buildOpenItemUri(account, opReference, DEFAULT_ACCOUNT_HOST);
    }

    /** Returns true for a 26-character alphanumeric 1Password vault or item identifier. */
    static boolean isOnePasswordId(String candidate) {
        if (candidate == null || candidate.length() != ONE_PASSWORD_ID_LENGTH) {
            return false;
        }
        for (int i = 0; i < candidate.length(); i++) {
            char ch = candidate.charAt(i);
            boolean ok = (ch >= 'a' && ch <= 'z')
                || (ch >= 'A' && ch <= 'Z')
                || (ch >= '0' && ch <= '9');
            if (!ok) {
                return false;
            }
        }
        return true;
    }

    /**
     * Returns a concise item search label from a resolved display label or {@code op://YourVault/item/field}
     * reference so the operator can locate the exact item in mobile 1Password quickly.
     */
    static String itemSearchHint(String displayLabel, String opReference) {
        if (displayLabel != null && !displayLabel.trim().isEmpty()) {
            String trimmed = displayLabel.trim();
            int slash = trimmed.indexOf(" / ");
            String itemPart = slash >= 0 ? trimmed.substring(slash + 3).trim() : trimmed;
            int paren = itemPart.lastIndexOf(" (");
            if (paren > 0 && itemPart.endsWith(")")) {
                itemPart = itemPart.substring(0, paren).trim();
            }
            if (!itemPart.isEmpty()) {
                return itemPart;
            }
        }
        if (opReference != null && opReference.startsWith("op://")) {
            String rest = opReference.substring(5);
            String[] parts = rest.split("/", 3);
            if (parts.length >= 2 && !parts[1].trim().isEmpty()) {
                return parts[1].trim();
            }
        }
        return "";
    }

    /** Returns the action label for the 1Password helper button based on whether an item hint exists. */
    static String openButtonLabel(String itemSearchHint) {
        return (itemSearchHint != null && !itemSearchHint.trim().isEmpty())
            ? "Copy Name & Open 1P"
            : "Open 1Password";
    }

    /** Formats the toast shown after copying the item search hint right before opening 1Password. */
    static String copiedAndOpeningToast(String itemSearchHint) {
        if (itemSearchHint == null || itemSearchHint.trim().isEmpty()) {
            return null;
        }
        return "Copied '" + itemSearchHint.trim() + "' \u2014 opening 1Password";
    }

    /** Formats a primary secret display value combining friendly label (when known) and raw {@code op://} reference. */
    static String formatReferenceSummary(String displayLabel, String opReference) {
        if (displayLabel != null && !displayLabel.trim().isEmpty()) {
            return displayLabel.trim() + "\n" + (opReference == null ? "" : opReference);
        }
        return opReference == null ? "" : opReference;
    }

    /** Masks the 1Password account identifier unless explicitly revealed by the operator. */
    static String formatAccountValue(String account, boolean revealed) {
        if (revealed) {
            return account == null ? "" : account;
        }
        return "Hidden (1Password account \u2014 tap Show)";
    }

    private static boolean containsControlOrWhitespace(String value) {
        for (int i = 0; i < value.length(); i++) {
            char ch = value.charAt(i);
            if (Character.isWhitespace(ch) || Character.isISOControl(ch)) {
                return true;
            }
        }
        return false;
    }

    private static boolean isValidHost(String host) {
        if (host.isEmpty() || host.length() > 253) {
            return false;
        }
        if (host.startsWith(".") || host.endsWith(".") || host.startsWith("-") || host.endsWith("-")) {
            return false;
        }
        if (host.contains("..")) {
            return false;
        }
        boolean hasDot = false;
        for (int i = 0; i < host.length(); i++) {
            char ch = host.charAt(i);
            if (ch == '.') {
                hasDot = true;
                continue;
            }
            boolean ok = (ch >= 'a' && ch <= 'z')
                || (ch >= 'A' && ch <= 'Z')
                || (ch >= '0' && ch <= '9')
                || ch == '-';
            if (!ok) {
                return false;
            }
        }
        return hasDot;
    }

    private static String percentEncode(String value) {
        byte[] bytes = value.getBytes(StandardCharsets.UTF_8);
        StringBuilder out = new StringBuilder(bytes.length);
        for (byte raw : bytes) {
            int b = raw & 0xFF;
            boolean unreserved = (b >= 'A' && b <= 'Z')
                || (b >= 'a' && b <= 'z')
                || (b >= '0' && b <= '9')
                || b == '-' || b == '.' || b == '_' || b == '~';
            if (unreserved) {
                out.append((char) b);
            } else {
                out.append('%');
                out.append(HEX[(b >>> 4) & 0x0F]);
                out.append(HEX[b & 0x0F]);
            }
        }
        return out.toString();
    }
}
