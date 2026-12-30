package dev.teamy.broker.dummy;

import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collections;
import java.util.List;

/** Explicit consent duration presets matching the broker's ApprovalDuration contract. */
enum ApprovalDuration {
    ONCE_15M(900L, "15m (once)", false, "15-minute lease from approval. Not remembered."),
    TEN_MINUTES(600L, "10m", true, "Remembered for 10 minutes (revocable anytime)."),
    THIRTY_MINUTES(1800L, "30m", true, "Remembered for 30 minutes (revocable anytime)."),
    ONE_HOUR(3600L, "1h", true, "Remembered for 1 hour (active lease up to 1 hour; revocable anytime)."),
    FOUR_HOURS(14400L, "4h", true, "Remembered for 4 hours (active lease up to 4 hours; revocable anytime)."),
    TWENTY_FOUR_HOURS(86400L, "24h", true, "Remembered for 24 hours (active lease up to 24 hours; revocable anytime)."),
    SEVEN_DAYS(604800L, "7d", true, "Remembered for 7 days (active lease up to 24 hours; revocable anytime).");

    static final long MAX_REMEMBER_SECONDS = 604800L;
    static final long MAX_APP_SIGNING_SECONDS = 14400L;
    static final long MAX_SERVICE_UPDATE_SECONDS = 1800L;
    static final long MAX_LOCAL_TLS_SECONDS = 0L;

    static final String TIER_STANDARD = "standard-secret";
    static final String TIER_APP_SIGNING = "app-code-signing";
    static final String TIER_SERVICE_UPDATE = "privileged-service-update";
    static final String TIER_LOCAL_TLS = "local-tls-signing";

    private static final List<ApprovalDuration> STANDARD_PRESETS = Collections.unmodifiableList(
        Arrays.asList(ONCE_15M, ONE_HOUR, FOUR_HOURS, TWENTY_FOUR_HOURS, SEVEN_DAYS)
    );
    private static final List<ApprovalDuration> APP_SIGNING_PRESETS = Collections.unmodifiableList(
        Arrays.asList(ONCE_15M, THIRTY_MINUTES, ONE_HOUR, FOUR_HOURS)
    );
    private static final List<ApprovalDuration> SERVICE_UPDATE_PRESETS = Collections.unmodifiableList(
        Arrays.asList(ONCE_15M, TEN_MINUTES, THIRTY_MINUTES)
    );
    private static final List<ApprovalDuration> LOCAL_TLS_PRESETS = Collections.singletonList(ONCE_15M);

    final long seconds;
    final String label;
    final boolean remembered;
    final String subtitle;

    ApprovalDuration(long seconds, String label, boolean remembered, String subtitle) {
        this.seconds = seconds;
        this.label = label;
        this.remembered = remembered;
        this.subtitle = subtitle;
    }

    static boolean isSigningTier(String tier) {
        return TIER_APP_SIGNING.equals(tier)
            || TIER_SERVICE_UPDATE.equals(tier)
            || TIER_LOCAL_TLS.equals(tier);
    }

    String labelForTier(String tier) {
        if (isSigningTier(tier) && this == ONCE_15M) {
            return "Once";
        }
        return label;
    }

    String subtitleForTier(String tier) {
        if (TIER_APP_SIGNING.equals(tier)) {
            switch (this) {
                case ONCE_15M:
                    return "Single-use: signs only this exact artifact SHA-256. Not remembered.";
                case THIRTY_MINUTES:
                    return "App signing window remembered for 30 minutes for this target app (revocable anytime).";
                case ONE_HOUR:
                    return "App signing window remembered for 1 hour for this target app (revocable anytime).";
                case FOUR_HOURS:
                    return "App signing window remembered for 4 hours for this target app (revocable anytime).";
                default:
                    return subtitle;
            }
        }
        if (TIER_SERVICE_UPDATE.equals(tier)) {
            switch (this) {
                case ONCE_15M:
                    return "Single-use: signs only this exact service update SHA-256. Not remembered.";
                case TEN_MINUTES:
                    return "Privileged service update iteration window for 10 minutes (revocable anytime).";
                case THIRTY_MINUTES:
                    return "Privileged service update iteration window for 30 minutes (revocable anytime).";
                default:
                    return subtitle;
            }
        }
        if (TIER_LOCAL_TLS.equals(tier) && this == ONCE_15M) {
            return "Single-use: issues one loopback TLS certificate from the Root CA. Not remembered.";
        }
        return subtitle;
    }

    static List<ApprovalDuration> availableForCap(long maxRememberSeconds) {
        return availableForTier(TIER_STANDARD, maxRememberSeconds);
    }

    static List<ApprovalDuration> availableForTier(String tier, long maxRememberSeconds) {
        final List<ApprovalDuration> presets;
        final long hardCap;
        if (TIER_SERVICE_UPDATE.equals(tier)) {
            presets = SERVICE_UPDATE_PRESETS;
            hardCap = MAX_SERVICE_UPDATE_SECONDS;
        } else if (TIER_APP_SIGNING.equals(tier)) {
            presets = APP_SIGNING_PRESETS;
            hardCap = MAX_APP_SIGNING_SECONDS;
        } else if (TIER_LOCAL_TLS.equals(tier)) {
            presets = LOCAL_TLS_PRESETS;
            hardCap = MAX_LOCAL_TLS_SECONDS;
        } else {
            presets = STANDARD_PRESETS;
            hardCap = MAX_REMEMBER_SECONDS;
        }
        long capped = Math.max(0L, Math.min(maxRememberSeconds, hardCap));
        List<ApprovalDuration> allowed = new ArrayList<>();
        for (ApprovalDuration duration : presets) {
            if (!duration.remembered || duration.seconds <= capped) {
                allowed.add(duration);
            }
        }
        return Collections.unmodifiableList(allowed);
    }

    static ApprovalDuration validateSelection(
            ApprovalDuration candidate,
            boolean credential,
            boolean syntheticFixture,
            long maxRememberSeconds) {
        if (candidate == null || !candidate.remembered) {
            return ONCE_15M;
        }
        if (!credential || syntheticFixture) {
            return null;
        }
        return validateForTier(candidate, TIER_STANDARD, maxRememberSeconds);
    }

    static ApprovalDuration validateForTier(
            ApprovalDuration candidate,
            String tier,
            long maxRememberSeconds) {
        if (candidate == null || !candidate.remembered) {
            return ONCE_15M;
        }
        List<ApprovalDuration> allowed = availableForTier(tier, maxRememberSeconds);
        return allowed.contains(candidate) ? candidate : null;
    }

    Long wireSeconds() {
        return remembered ? Long.valueOf(seconds) : null;
    }
}
