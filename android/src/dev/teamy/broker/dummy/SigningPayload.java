package dev.teamy.broker.dummy;

import java.util.Locale;
import java.util.Objects;
import org.json.JSONObject;

/** Immutable validated metadata for a broker-internal `sign-artifact-v1` phone approval request. */
final class SigningPayload {
    private static final int MAX_FIELD_LEN = 1024;
    private static final int MAX_SHORT_LEN = 256;

    final String tier;
    final String targetApp;
    final String artifactName;
    final String artifactPath;
    final String expectedSha256;
    final String requestingApp;
    final String purpose;
    final String account;
    final String pfxSecretRef;
    final String passphraseSecretRef;
    final long connectedProcessId;
    final boolean pfxCached;
    final boolean isApk;
    final String apkSigningAlias;
    final String apkExpectedSignerSha256;
    final String displayLabel;
    final String callerChain;
    final long maxGrantDurationSeconds;

    private SigningPayload(
        String tier,
        String targetApp,
        String artifactName,
        String artifactPath,
        String expectedSha256,
        String requestingApp,
        String purpose,
        String account,
        String pfxSecretRef,
        String passphraseSecretRef,
        long connectedProcessId,
        boolean pfxCached,
        boolean isApk,
        String apkSigningAlias,
        String apkExpectedSignerSha256,
        String displayLabel,
        String callerChain,
        long maxGrantDurationSeconds
    ) {
        this.tier = tier;
        this.targetApp = targetApp;
        this.artifactName = artifactName;
        this.artifactPath = artifactPath;
        this.expectedSha256 = expectedSha256;
        this.requestingApp = requestingApp;
        this.purpose = purpose;
        this.account = account;
        this.pfxSecretRef = pfxSecretRef;
        this.passphraseSecretRef = passphraseSecretRef;
        this.connectedProcessId = connectedProcessId;
        this.pfxCached = pfxCached;
        this.isApk = isApk;
        this.apkSigningAlias = apkSigningAlias;
        this.apkExpectedSignerSha256 = apkExpectedSignerSha256;
        this.displayLabel = displayLabel;
        this.callerChain = callerChain;
        this.maxGrantDurationSeconds = maxGrantDurationSeconds;
    }

    static SigningPayload fromJson(JSONObject json) throws Exception {
        if (json == null) {
            throw new Exception("signing context missing");
        }
        String tier = requireString(json, "tier", MAX_SHORT_LEN);
        if (!ApprovalDuration.isSigningTier(tier)) {
            throw new Exception("signing tier rejected");
        }
        String targetApp = requireString(json, "target_app", MAX_SHORT_LEN);
        String artifactName = requireString(json, "artifact_name", MAX_FIELD_LEN);
        String artifactPath = requireString(json, "artifact_path", MAX_FIELD_LEN);
        String expectedSha256 = normalizeSha256(requireString(json, "expected_sha256", 64));
        String requestingApp = requireString(json, "requesting_app", MAX_SHORT_LEN);
        String purpose = requireString(json, "purpose", MAX_FIELD_LEN);
        String account = requireString(json, "account", MAX_FIELD_LEN);
        String pfxSecretRef = requireOpRef(json, "pfx_secret_ref");
        String passphraseSecretRef = requireOpRef(json, "passphrase_secret_ref");
        long connectedProcessId = requireIntegral(json, "connected_process_id");
        if (connectedProcessId < 0L || connectedProcessId > 0xFFFFFFFFL) {
            throw new Exception("connected_process_id out of range");
        }
        boolean pfxCached = requireBoolean(json, "pfx_cached");
        boolean isApk = requireBoolean(json, "is_apk");

        String apkSigningAlias = optionalString(json, "apk_signing_alias", MAX_SHORT_LEN);
        String rawApkCert = optionalString(json, "apk_expected_signer_sha256", 64);
        String apkExpectedSignerSha256 = rawApkCert == null ? null : normalizeSha256(rawApkCert);
        if (isApk && (apkSigningAlias == null || apkExpectedSignerSha256 == null)) {
            throw new Exception("APK signing metadata incomplete");
        }
        if (!isApk && (apkSigningAlias != null || apkExpectedSignerSha256 != null)) {
            throw new Exception("unexpected APK metadata on non-APK request");
        }
        if (isApk && !ApprovalDuration.TIER_APP_SIGNING.equals(tier)) {
            throw new Exception("APK signing requires app-code-signing tier");
        }

        String displayLabel = optionalString(json, "display_label", MAX_FIELD_LEN);
        String callerChain = optionalString(json, "caller_chain", MAX_FIELD_LEN);
        long maxGrantDurationSeconds = 0L;
        if (json.has("max_grant_duration_seconds") && !json.isNull("max_grant_duration_seconds")) {
            long rawCap = requireIntegral(json, "max_grant_duration_seconds");
            long tierCap = ApprovalDuration.TIER_SERVICE_UPDATE.equals(tier)
                ? ApprovalDuration.MAX_SERVICE_UPDATE_SECONDS
                : ApprovalDuration.MAX_APP_SIGNING_SECONDS;
            if (rawCap < 0L || rawCap > tierCap) {
                throw new Exception("signing duration cap rejected");
            }
            maxGrantDurationSeconds = rawCap;
        }

        return new SigningPayload(
            tier,
            targetApp,
            artifactName,
            artifactPath,
            expectedSha256,
            requestingApp,
            purpose,
            account,
            pfxSecretRef,
            passphraseSecretRef,
            connectedProcessId,
            pfxCached,
            isApk,
            apkSigningAlias,
            apkExpectedSignerSha256,
            displayLabel,
            callerChain,
            maxGrantDurationSeconds
        );
    }

    boolean isTier1() {
        return ApprovalDuration.TIER_SERVICE_UPDATE.equals(tier);
    }

    String badgeText() {
        if (isTier1()) {
            return "TIER 1 · SERVICE UPDATE SIGNING";
        }
        return isApk ? "TIER 2 · ANDROID APK SIGNING" : "TIER 2 · APP & SCRIPT SIGNING";
    }

    private static String requireOpRef(JSONObject json, String key) throws Exception {
        String value = requireString(json, key, MAX_FIELD_LEN);
        if (!value.startsWith("op://")) {
            throw new Exception("op:// reference required");
        }
        return value;
    }

    private static String requireString(JSONObject json, String key, int maxLen) throws Exception {
        if (!json.has(key) || json.isNull(key)) {
            throw new Exception("missing signing field: " + key);
        }
        Object raw = json.get(key);
        if (!(raw instanceof String)) {
            throw new Exception("invalid signing string field: " + key);
        }
        String value = (String) raw;
        validateText(value, maxLen);
        return value;
    }

    private static String optionalString(JSONObject json, String key, int maxLen) throws Exception {
        if (!json.has(key) || json.isNull(key)) {
            return null;
        }
        Object raw = json.get(key);
        if (!(raw instanceof String)) {
            throw new Exception("invalid optional signing string field: " + key);
        }
        String value = (String) raw;
        validateText(value, maxLen);
        return value;
    }

    private static long requireIntegral(JSONObject json, String key) throws Exception {
        if (!json.has(key) || json.isNull(key)) {
            throw new Exception("missing signing integer field: " + key);
        }
        Object raw = json.get(key);
        if (raw instanceof Integer) {
            return ((Integer) raw).longValue();
        }
        if (raw instanceof Long) {
            return ((Long) raw).longValue();
        }
        throw new Exception("invalid signing integer field: " + key);
    }

    private static boolean requireBoolean(JSONObject json, String key) throws Exception {
        if (!json.has(key) || json.isNull(key)) {
            throw new Exception("missing signing boolean field: " + key);
        }
        Object raw = json.get(key);
        if (raw instanceof Boolean) {
            return ((Boolean) raw).booleanValue();
        }
        throw new Exception("invalid signing boolean field: " + key);
    }

    private static void validateText(String value, int maxLen) throws Exception {
        if (value.isEmpty() || value.length() > maxLen) {
            throw new Exception("signing field length rejected");
        }
        for (int i = 0; i < value.length(); i++) {
            if (Character.isISOControl(value.charAt(i))) {
                throw new Exception("signing field control character rejected");
            }
        }
    }

    private static String normalizeSha256(String value) throws Exception {
        if (value == null || value.length() != 64) {
            throw new Exception("SHA-256 must be 64 hex characters");
        }
        for (int i = 0; i < value.length(); i++) {
            char ch = value.charAt(i);
            boolean isHex = (ch >= '0' && ch <= '9')
                || (ch >= 'a' && ch <= 'f')
                || (ch >= 'A' && ch <= 'F');
            if (!isHex) {
                throw new Exception("SHA-256 must be hexadecimal");
            }
        }
        return value.toUpperCase(Locale.ROOT);
    }

    @Override
    public boolean equals(Object other) {
        if (this == other) return true;
        if (!(other instanceof SigningPayload)) return false;
        SigningPayload that = (SigningPayload) other;
        return connectedProcessId == that.connectedProcessId
            && pfxCached == that.pfxCached
            && isApk == that.isApk
            && maxGrantDurationSeconds == that.maxGrantDurationSeconds
            && tier.equals(that.tier)
            && targetApp.equals(that.targetApp)
            && artifactName.equals(that.artifactName)
            && artifactPath.equals(that.artifactPath)
            && expectedSha256.equals(that.expectedSha256)
            && requestingApp.equals(that.requestingApp)
            && purpose.equals(that.purpose)
            && account.equals(that.account)
            && pfxSecretRef.equals(that.pfxSecretRef)
            && passphraseSecretRef.equals(that.passphraseSecretRef)
            && Objects.equals(apkSigningAlias, that.apkSigningAlias)
            && Objects.equals(apkExpectedSignerSha256, that.apkExpectedSignerSha256)
            && Objects.equals(displayLabel, that.displayLabel)
            && Objects.equals(callerChain, that.callerChain);
    }

    @Override
    public int hashCode() {
        return Objects.hash(
            tier, targetApp, artifactName, artifactPath, expectedSha256,
            requestingApp, purpose, account, pfxSecretRef, passphraseSecretRef,
            connectedProcessId, pfxCached, isApk, apkSigningAlias,
            apkExpectedSignerSha256, displayLabel, callerChain, maxGrantDurationSeconds
        );
    }

    @Override
    public String toString() {
        return "SigningPayload([metadata redacted])";
    }
}
