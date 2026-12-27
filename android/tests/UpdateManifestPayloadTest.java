package dev.teamy.broker.dummy;

import java.nio.charset.StandardCharsets;
import org.json.JSONObject;

public final class UpdateManifestPayloadTest {
    private static final String GOLDEN_SHA256 =
        "d297da2ca2bb534ac08f3826ad3e9377a5d7d14dc7cf142fff36a18bd0f6efc6";

    private static void check(boolean condition, String message) {
        if (!condition) {
            throw new AssertionError(message);
        }
    }

    interface Action {
        void run() throws Exception;
    }

    private static void rejects(Action action, String label) throws Exception {
        try {
            action.run();
        } catch (Exception expected) {
            return;
        }
        throw new AssertionError("Expected rejection: " + label);
    }

    private static String repeat(char ch, int count) {
        StringBuilder sb = new StringBuilder(count);
        for (int i = 0; i < count; i++) {
            sb.append(ch);
        }
        return sb.toString();
    }

    private static JSONObject sampleJson() throws Exception {
        return new JSONObject()
            .put("schema_version", 1)
            .put("target_service", "teamy-mft-daemon")
            .put("app_version", "0.7.1")
            .put("git_revision", "d0495be")
            .put("build_unix_ms", 1770000000000L)
            .put("update_sequence", 42L)
            .put("exe_sha256", repeat('A', 64));
    }

    public static void main(String[] args) throws Exception {
        UpdateManifestPayload parsed = UpdateManifestPayload.fromJson(sampleJson());
        check(parsed.schemaVersion == 1, "schemaVersion mismatch");
        check("teamy-mft-daemon".equals(parsed.targetService), "targetService mismatch");
        check("0.7.1".equals(parsed.appVersion), "appVersion mismatch");
        check("d0495be".equals(parsed.gitRevision), "gitRevision mismatch");
        check(parsed.buildUnixMs == 1770000000000L, "buildUnixMs mismatch");
        check(parsed.updateSequence == 42L, "updateSequence mismatch");
        check(repeat('a', 64).equals(parsed.exeSha256), "exeSha256 must normalize to lowercase");

        String expectedCanonical = "teamy-mft-signed-update-manifest-v1\n"
            + "schema_version=1\n"
            + "target_service=teamy-mft-daemon\n"
            + "app_version=0.7.1\n"
            + "git_revision=d0495be\n"
            + "build_unix_ms=1770000000000\n"
            + "update_sequence=42\n"
            + "exe_sha256=" + repeat('a', 64) + "\n";
        check(
            expectedCanonical.equals(new String(parsed.canonicalBytes(), StandardCharsets.UTF_8)),
            "canonical payload text mismatch"
        );
        String actualDigest = parsed.manifestDigestHex();
        check(
            GOLDEN_SHA256.equals(actualDigest),
            "golden SHA-256 mismatch: expected " + GOLDEN_SHA256 + ", got " + actualDigest
        );

        UpdateManifestPayload equalCopy = UpdateManifestPayload.fromJson(sampleJson());
        check(parsed.equals(equalCopy) && parsed.hashCode() == equalCopy.hashCode(), "value equality failed");

        rejects(() -> UpdateManifestPayload.fromJson(null), "null JSON");

        JSONObject extraField = sampleJson().put("extra", "nope");
        rejects(() -> UpdateManifestPayload.fromJson(extraField), "extra field");

        JSONObject missingField = sampleJson();
        missingField.put("exe_sha256", null);
        rejects(() -> UpdateManifestPayload.fromJson(missingField), "missing field");

        JSONObject wrongSchema = sampleJson().put("schema_version", 2);
        rejects(() -> UpdateManifestPayload.fromJson(wrongSchema), "schema_version 2");

        JSONObject stringSchema = sampleJson().put("schema_version", "1");
        rejects(() -> UpdateManifestPayload.fromJson(stringSchema), "string schema_version");

        JSONObject zeroBuild = sampleJson().put("build_unix_ms", 0L);
        rejects(() -> UpdateManifestPayload.fromJson(zeroBuild), "zero build_unix_ms");

        JSONObject negativeBuild = sampleJson().put("build_unix_ms", -1L);
        rejects(() -> UpdateManifestPayload.fromJson(negativeBuild), "negative build_unix_ms");

        JSONObject floatBuild = sampleJson().put("build_unix_ms", Double.valueOf(1770000000000.0));
        rejects(() -> UpdateManifestPayload.fromJson(floatBuild), "double build_unix_ms");

        JSONObject zeroSeq = sampleJson().put("update_sequence", 0L);
        rejects(() -> UpdateManifestPayload.fromJson(zeroSeq), "zero update_sequence");

        JSONObject paddedField = sampleJson().put("target_service", " teamy-mft-daemon");
        rejects(() -> UpdateManifestPayload.fromJson(paddedField), "leading whitespace");

        JSONObject newlineField = sampleJson().put("git_revision", "d0495be\nfake=1");
        rejects(() -> UpdateManifestPayload.fromJson(newlineField), "newline injection");

        JSONObject controlField = sampleJson().put("app_version", "0.7.1\u0000");
        rejects(() -> UpdateManifestPayload.fromJson(controlField), "control character");

        JSONObject overlongField = sampleJson().put("target_service", repeat('x', 257));
        rejects(() -> UpdateManifestPayload.fromJson(overlongField), "overlong field");

        JSONObject badShaShort = sampleJson().put("exe_sha256", repeat('a', 63));
        rejects(() -> UpdateManifestPayload.fromJson(badShaShort), "short sha256");

        JSONObject badShaNonHex = sampleJson().put("exe_sha256", repeat('g', 64));
        rejects(() -> UpdateManifestPayload.fromJson(badShaNonHex), "non-hex sha256");

        System.out.println("UpdateManifestPayloadTest passed");
    }
}
