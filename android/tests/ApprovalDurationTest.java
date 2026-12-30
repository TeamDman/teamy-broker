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
        if (!clamped.equals(Arrays.asList(
                ApprovalDuration.ONCE_15M,
                ApprovalDuration.ONE_HOUR,
                ApprovalDuration.FOUR_HOURS,
                ApprovalDuration.TWENTY_FOUR_HOURS,
                ApprovalDuration.SEVEN_DAYS))) {
            throw new AssertionError("oversized cap must clamp to standard presets");
        }

        // Tier 1 privileged-service-update closed preset set & hard cap (30m)
        List<ApprovalDuration> tier1All = ApprovalDuration.availableForTier(
                ApprovalDuration.TIER_SERVICE_UPDATE, ApprovalDuration.MAX_REMEMBER_SECONDS);
        if (!tier1All.equals(Arrays.asList(
                ApprovalDuration.ONCE_15M,
                ApprovalDuration.TEN_MINUTES,
                ApprovalDuration.THIRTY_MINUTES))) {
            throw new AssertionError("Tier 1 presets mismatch");
        }
        if (!"Once".equals(ApprovalDuration.ONCE_15M.labelForTier(ApprovalDuration.TIER_SERVICE_UPDATE))) {
            throw new AssertionError("Tier 1 single-use label must be Once");
        }
        if (ApprovalDuration.validateForTier(ApprovalDuration.ONE_HOUR, ApprovalDuration.TIER_SERVICE_UPDATE, 604800L) != null) {
            throw new AssertionError("Tier 1 must reject 1h");
        }
        if (ApprovalDuration.validateForTier(ApprovalDuration.THIRTY_MINUTES, ApprovalDuration.TIER_SERVICE_UPDATE, 600L) != null) {
            throw new AssertionError("Tier 1 must enforce 600s cap");
        }
        if (ApprovalDuration.validateForTier(ApprovalDuration.TEN_MINUTES, ApprovalDuration.TIER_SERVICE_UPDATE, 600L)
                != ApprovalDuration.TEN_MINUTES) {
            throw new AssertionError("Tier 1 must accept 10m within 600s cap");
        }

        // Tier 2 app-code-signing closed preset set & hard cap (4h)
        List<ApprovalDuration> tier2All = ApprovalDuration.availableForTier(
                ApprovalDuration.TIER_APP_SIGNING, ApprovalDuration.MAX_REMEMBER_SECONDS);
        if (!tier2All.equals(Arrays.asList(
                ApprovalDuration.ONCE_15M,
                ApprovalDuration.THIRTY_MINUTES,
                ApprovalDuration.ONE_HOUR,
                ApprovalDuration.FOUR_HOURS))) {
            throw new AssertionError("Tier 2 presets mismatch");
        }
        if (ApprovalDuration.validateForTier(ApprovalDuration.TEN_MINUTES, ApprovalDuration.TIER_APP_SIGNING, 14400L) != null) {
            throw new AssertionError("Tier 2 must reject 10m");
        }
        if (ApprovalDuration.validateForTier(ApprovalDuration.TWENTY_FOUR_HOURS, ApprovalDuration.TIER_APP_SIGNING, 604800L) != null) {
            throw new AssertionError("Tier 2 must reject 24h");
        }
        if (ApprovalDuration.validateForTier(ApprovalDuration.THIRTY_MINUTES, ApprovalDuration.TIER_APP_SIGNING, 3600L)
                != ApprovalDuration.THIRTY_MINUTES) {
            throw new AssertionError("Tier 2 must accept 30m within 1h cap");
        }

        // Local TLS certificate issuance (local-tls-signing) is strictly single-use only
        if (!ApprovalDuration.isSigningTier(ApprovalDuration.TIER_LOCAL_TLS)) {
            throw new AssertionError("local-tls-signing must be recognized as a signing tier");
        }
        List<ApprovalDuration> localTlsAll = ApprovalDuration.availableForTier(
                ApprovalDuration.TIER_LOCAL_TLS, ApprovalDuration.MAX_REMEMBER_SECONDS);
        if (!localTlsAll.equals(Arrays.asList(ApprovalDuration.ONCE_15M))) {
            throw new AssertionError("local-tls-signing must allow ONLY ONCE_15M");
        }
        if (!"Once".equals(ApprovalDuration.ONCE_15M.labelForTier(ApprovalDuration.TIER_LOCAL_TLS))) {
            throw new AssertionError("local-tls-signing single-use label must be Once");
        }
        if (!ApprovalDuration.ONCE_15M.subtitleForTier(ApprovalDuration.TIER_LOCAL_TLS).contains("Root CA")) {
            throw new AssertionError("local-tls-signing subtitle must mention Root CA");
        }
        if (ApprovalDuration.validateForTier(ApprovalDuration.ONCE_15M, ApprovalDuration.TIER_LOCAL_TLS, 0L)
                != ApprovalDuration.ONCE_15M) {
            throw new AssertionError("local-tls-signing must accept ONCE_15M");
        }
        for (ApprovalDuration remembered : Arrays.asList(
                ApprovalDuration.TEN_MINUTES,
                ApprovalDuration.THIRTY_MINUTES,
                ApprovalDuration.ONE_HOUR,
                ApprovalDuration.FOUR_HOURS,
                ApprovalDuration.TWENTY_FOUR_HOURS,
                ApprovalDuration.SEVEN_DAYS)) {
            if (ApprovalDuration.validateForTier(remembered, ApprovalDuration.TIER_LOCAL_TLS, ApprovalDuration.MAX_REMEMBER_SECONDS) != null) {
                throw new AssertionError("local-tls-signing must reject remembered duration: " + remembered);
            }
        }

        if (ApprovalDuration.ONCE_15M.wireSeconds() != null) {
            throw new AssertionError("ONCE_15M must omit duration_seconds for backwards compatibility");
        }
        if (!Long.valueOf(600L).equals(ApprovalDuration.TEN_MINUTES.wireSeconds())) {
            throw new AssertionError("TEN_MINUTES wireSeconds mismatch");
        }
        if (!Long.valueOf(1800L).equals(ApprovalDuration.THIRTY_MINUTES.wireSeconds())) {
            throw new AssertionError("THIRTY_MINUTES wireSeconds mismatch");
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
