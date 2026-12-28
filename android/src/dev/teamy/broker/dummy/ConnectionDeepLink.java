package dev.teamy.broker.dummy;

/**
 * Pure policy for routing {@code teamy-broker-connect://} deep links and clearing
 * stale enrollment feedback once the approval connection starts.
 */
final class ConnectionDeepLink {
    static final String SCHEME_PREFIX = "teamy-broker-connect://";
    static final String FEEDBACK_APPLIED =
        "Connection string applied from link \u2713 Tap Pair Phone below.";
    static final String FEEDBACK_ALREADY_PAIRED =
        "Already paired \u2014 revoke or replace pairing before applying a new connection string.";
    static final String FEEDBACK_BUSY =
        "Stop active pairing and the approval connection before applying a new connection string.";
    static final String FEEDBACK_REJECTED =
        "Connection link rejected \u2014 verify the full teamy-broker-connect://v1?... URI.";

    enum Action {
        IGNORE,
        APPLY,
        ALREADY_PAIRED,
        BUSY,
        REJECTED
    }

    static final class Decision {
        final Action action;
        final PrivatePhoneConfig config;
        final String message;

        private Decision(Action action, PrivatePhoneConfig config, String message) {
            this.action = action;
            this.config = config;
            this.message = message;
        }
    }

    private ConnectionDeepLink() {}

    static boolean isDeepLink(String rawUri) {
        return rawUri != null && rawUri.startsWith(SCHEME_PREFIX);
    }

    /**
     * Validates a {@code teamy-broker-connect://} URI via {@link PhoneConnectionString#parse}
     * and decides whether the caller may apply it without overwriting a paired relationship.
     */
    static Decision evaluate(String rawUri, boolean paired, boolean sessionBusy) {
        if (!isDeepLink(rawUri)) {
            return new Decision(Action.IGNORE, null, "");
        }
        final PrivatePhoneConfig parsed;
        try {
            parsed = PhoneConnectionString.parse(rawUri);
        } catch (Exception rejected) {
            return new Decision(Action.REJECTED, null, FEEDBACK_REJECTED);
        }
        if (paired) {
            return new Decision(Action.ALREADY_PAIRED, null, FEEDBACK_ALREADY_PAIRED);
        }
        if (sessionBusy) {
            return new Decision(Action.BUSY, null, FEEDBACK_BUSY);
        }
        return new Decision(Action.APPLY, parsed, FEEDBACK_APPLIED);
    }

    /**
     * Clears non-error enrollment prompts once the phone is paired and the approval service is running or connected.
     */
    static boolean shouldClearPairingFeedback(
        boolean paired,
        boolean connected,
        boolean serviceRunning,
        boolean feedbackIsError,
        String feedback
    ) {
        return paired
            && (connected || serviceRunning)
            && !feedbackIsError
            && feedback != null
            && !feedback.isEmpty();
    }
}
