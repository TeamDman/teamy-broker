package dev.teamy.broker.dummy;

import java.util.ArrayList;
import java.util.Collections;
import java.util.List;

/** Explicit consent duration presets matching the broker's ApprovalDuration contract. */
enum ApprovalDuration {
    ONCE_15M(900L, "15m (once)", false, "15-minute lease from approval. Not remembered."),
    ONE_HOUR(3600L, "1h", true, "Remembered for 1 hour (active lease up to 1 hour; revocable anytime)."),
    FOUR_HOURS(14400L, "4h", true, "Remembered for 4 hours (active lease up to 4 hours; revocable anytime)."),
    TWENTY_FOUR_HOURS(86400L, "24h", true, "Remembered for 24 hours (active lease up to 24 hours; revocable anytime)."),
    SEVEN_DAYS(604800L, "7d", true, "Remembered for 7 days (active lease up to 24 hours; revocable anytime).");

    static final long MAX_REMEMBER_SECONDS = 604800L;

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

    static List<ApprovalDuration> availableForCap(long maxRememberSeconds) {
        long capped = Math.max(0L, Math.min(maxRememberSeconds, MAX_REMEMBER_SECONDS));
        List<ApprovalDuration> allowed = new ArrayList<>();
        for (ApprovalDuration duration : values()) {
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
        long capped = Math.max(0L, Math.min(maxRememberSeconds, MAX_REMEMBER_SECONDS));
        return candidate.seconds <= capped ? candidate : null;
    }

    Long wireSeconds() {
        return remembered ? Long.valueOf(seconds) : null;
    }
}
