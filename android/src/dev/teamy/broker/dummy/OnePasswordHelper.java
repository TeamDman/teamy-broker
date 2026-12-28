package dev.teamy.broker.dummy;

/** Pure helper for human-readable 1Password item labels and masked account display on Android. */
final class OnePasswordHelper {
    static final String[] ANDROID_PACKAGE_CANDIDATES = {
        "com.onepassword.android",
        "com.agilebits.onepassword"
    };

    private OnePasswordHelper() {}

    /**
     * Returns a concise item search label from a resolved display label or `op://YourVault/item/field`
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

    /** Formats a primary secret display value combining friendly label (when known) and raw `op://` reference. */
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
        return "Hidden (1Password account — tap Show)";
    }
}
