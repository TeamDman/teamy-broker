package dev.teamy.broker.dummy;

import java.nio.charset.StandardCharsets;
import java.security.MessageDigest;
import java.util.Locale;
import java.util.Objects;
import org.json.JSONObject;

/** Immutable validated update manifest payload matching teamy-mft's canonical signing bytes. */
final class UpdateManifestPayload {
    static final int SCHEMA_VERSION = 1;
    private static final int MAX_FIELD_LENGTH = 256;

    final int schemaVersion;
    final String targetService;
    final String appVersion;
    final String gitRevision;
    final long buildUnixMs;
    final long updateSequence;
    final String exeSha256;

    private UpdateManifestPayload(
        int schemaVersion,
        String targetService,
        String appVersion,
        String gitRevision,
        long buildUnixMs,
        long updateSequence,
        String exeSha256
    ) {
        this.schemaVersion = schemaVersion;
        this.targetService = targetService;
        this.appVersion = appVersion;
        this.gitRevision = gitRevision;
        this.buildUnixMs = buildUnixMs;
        this.updateSequence = updateSequence;
        this.exeSha256 = exeSha256;
    }

    static UpdateManifestPayload of(
        int schemaVersion,
        String targetService,
        String appVersion,
        String gitRevision,
        long buildUnixMs,
        long updateSequence,
        String exeSha256
    ) throws Exception {
        if (schemaVersion != SCHEMA_VERSION) {
            throw new Exception("unsupported manifest schema_version");
        }
        validateField(targetService);
        validateField(appVersion);
        validateField(gitRevision);
        if (buildUnixMs <= 0L) {
            throw new Exception("manifest build_unix_ms must be > 0");
        }
        if (updateSequence <= 0L) {
            throw new Exception("manifest update_sequence must be > 0");
        }
        String normalizedSha = normalizeSha256(exeSha256);
        return new UpdateManifestPayload(
            schemaVersion,
            targetService,
            appVersion,
            gitRevision,
            buildUnixMs,
            updateSequence,
            normalizedSha
        );
    }

    static UpdateManifestPayload fromJson(JSONObject json) throws Exception {
        if (json == null || json.length() != 7) {
            throw new Exception("update manifest JSON shape rejected");
        }
        long schemaVersion = requireStrictIntegral(json, "schema_version");
        if (schemaVersion != SCHEMA_VERSION) {
            throw new Exception("unsupported manifest schema_version");
        }
        String targetService = requireStrictString(json, "target_service");
        String appVersion = requireStrictString(json, "app_version");
        String gitRevision = requireStrictString(json, "git_revision");
        long buildUnixMs = requireStrictIntegral(json, "build_unix_ms");
        long updateSequence = requireStrictIntegral(json, "update_sequence");
        String exeSha256 = requireStrictString(json, "exe_sha256");
        return of(
            (int) schemaVersion,
            targetService,
            appVersion,
            gitRevision,
            buildUnixMs,
            updateSequence,
            exeSha256
        );
    }

    byte[] canonicalBytes() {
        String payload = "teamy-mft-signed-update-manifest-v1\n"
            + "schema_version=" + schemaVersion + "\n"
            + "target_service=" + targetService + "\n"
            + "app_version=" + appVersion + "\n"
            + "git_revision=" + gitRevision + "\n"
            + "build_unix_ms=" + buildUnixMs + "\n"
            + "update_sequence=" + updateSequence + "\n"
            + "exe_sha256=" + exeSha256 + "\n";
        return payload.getBytes(StandardCharsets.UTF_8);
    }

    String manifestDigestHex() throws Exception {
        byte[] digest = MessageDigest.getInstance("SHA-256").digest(canonicalBytes());
        StringBuilder hex = new StringBuilder(64);
        for (byte b : digest) {
            hex.append(String.format(Locale.ROOT, "%02x", b & 0xff));
        }
        return hex.toString();
    }

    private static String requireStrictString(JSONObject json, String key) throws Exception {
        if (!json.has(key) || json.isNull(key)) {
            throw new Exception("missing update manifest field: " + key);
        }
        Object raw = json.get(key);
        if (!(raw instanceof String)) {
            throw new Exception("invalid update manifest string field: " + key);
        }
        return (String) raw;
    }

    private static long requireStrictIntegral(JSONObject json, String key) throws Exception {
        if (!json.has(key) || json.isNull(key)) {
            throw new Exception("missing update manifest field: " + key);
        }
        Object raw = json.get(key);
        if (raw instanceof Integer) {
            return ((Integer) raw).longValue();
        }
        if (raw instanceof Long) {
            return ((Long) raw).longValue();
        }
        throw new Exception("invalid update manifest integer field: " + key);
    }

    private static void validateField(String value) throws Exception {
        if (value == null || value.isEmpty() || value.length() > MAX_FIELD_LENGTH) {
            throw new Exception("invalid update manifest field length");
        }
        if (!value.trim().equals(value)
            || Character.isWhitespace(value.charAt(0))
            || Character.isWhitespace(value.charAt(value.length() - 1))) {
            throw new Exception("update manifest field must be trimmed");
        }
        for (int i = 0; i < value.length(); i++) {
            char ch = value.charAt(i);
            if (ch == '\r' || ch == '\n' || Character.isISOControl(ch)) {
                throw new Exception("update manifest field contains control character");
            }
        }
    }

    private static String normalizeSha256(String value) throws Exception {
        if (value == null || value.length() != 64) {
            throw new Exception("manifest exe_sha256 must be 64 hex characters");
        }
        for (int i = 0; i < value.length(); i++) {
            char ch = value.charAt(i);
            boolean isHex = (ch >= '0' && ch <= '9')
                || (ch >= 'a' && ch <= 'f')
                || (ch >= 'A' && ch <= 'F');
            if (!isHex) {
                throw new Exception("manifest exe_sha256 must be hexadecimal");
            }
        }
        return value.toLowerCase(Locale.ROOT);
    }

    @Override
    public boolean equals(Object other) {
        if (this == other) {
            return true;
        }
        if (!(other instanceof UpdateManifestPayload)) {
            return false;
        }
        UpdateManifestPayload that = (UpdateManifestPayload) other;
        return schemaVersion == that.schemaVersion
            && buildUnixMs == that.buildUnixMs
            && updateSequence == that.updateSequence
            && targetService.equals(that.targetService)
            && appVersion.equals(that.appVersion)
            && gitRevision.equals(that.gitRevision)
            && exeSha256.equals(that.exeSha256);
    }

    @Override
    public int hashCode() {
        return Objects.hash(
            schemaVersion,
            targetService,
            appVersion,
            gitRevision,
            buildUnixMs,
            updateSequence,
            exeSha256
        );
    }
}
