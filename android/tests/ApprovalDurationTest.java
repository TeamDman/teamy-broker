package dev.teamy.broker.dummy;

import java.util.Arrays;
import java.util.List;

public final class ApprovalDurationTest {
    public static void main(String[] args) {
        List<ApprovalDuration> zero = ApprovalDuration.availableForCap(0L);
        if (!zero.equals(Arrays.asList(ApprovalDuration.ONCE_15M))) {
            throw new AssertionError("zero cap must allow only ONCE_15M");
        }
        List<ApprovalDuration> negative = ApprovalDuration.availableForCap(-10L);
        if (!negative.equals(Arrays.asList(ApprovalDuration.ONCE_15M))) {
            throw new AssertionError("negative cap must allow only ONCE_15M");
        }
        List<ApprovalDuration> oneHour = ApprovalDuration.availableForCap(3600L);
        if (!oneHour.equals(Arrays.asList(ApprovalDuration.ONCE_15M, ApprovalDuration.ONE_HOUR))) {
            throw new AssertionError("3600s cap mismatch");
        }
        List<ApprovalDuration> fourHours = ApprovalDuration.availableForCap(14400L);
        if (!fourHours.equals(Arrays.asList(
                ApprovalDuration.ONCE_15M,
                ApprovalDuration.ONE_HOUR,
                ApprovalDuration.FOUR_HOURS))) {
            throw new AssertionError("14400s cap mismatch");
        }
        List<ApprovalDuration> clamped = ApprovalDuration.availableForCap(ApprovalDuration.MAX_REMEMBER_SECONDS * 10L);
        if (clamped.size() != ApprovalDuration.values().length) {
            throw new AssertionError("oversized cap must clamp to all presets");
        }

        if (ApprovalDuration.ONCE_15M.wireSeconds() != null) {
            throw new AssertionError("ONCE_15M must omit duration_seconds for backwards compatibility");
        }
        if (!Long.valueOf(14400L).equals(ApprovalDuration.FOUR_HOURS.wireSeconds())) {
            throw new AssertionError("FOUR_HOURS wireSeconds mismatch");
        }
        if (!Long.valueOf(604800L).equals(ApprovalDuration.SEVEN_DAYS.wireSeconds())) {
            throw new AssertionError("SEVEN_DAYS wireSeconds mismatch");
        }

        if (ApprovalDuration.validateSelection(null, false, false, 0L) != ApprovalDuration.ONCE_15M) {
            throw new AssertionError("null duration must default to ONCE_15M");
        }
        if (ApprovalDuration.validateSelection(ApprovalDuration.ONCE_15M, false, false, 0L) != ApprovalDuration.ONCE_15M) {
            throw new AssertionError("ONCE_15M must be accepted everywhere");
        }
        if (ApprovalDuration.validateSelection(ApprovalDuration.ONE_HOUR, false, false, 604800L) != null) {
            throw new AssertionError("preview must reject remembered duration");
        }
        if (ApprovalDuration.validateSelection(ApprovalDuration.ONE_HOUR, true, true, 604800L) != null) {
            throw new AssertionError("synthetic fixture must reject remembered duration");
        }
        if (ApprovalDuration.validateSelection(ApprovalDuration.FOUR_HOURS, true, false, 3600L) != null) {
            throw new AssertionError("duration exceeding cap must be rejected");
        }
        if (ApprovalDuration.validateSelection(ApprovalDuration.FOUR_HOURS, true, false, 14400L) != ApprovalDuration.FOUR_HOURS) {
            throw new AssertionError("valid duration within cap must be accepted");
        }
        System.out.println("ApprovalDurationTest passed");
    }
}
