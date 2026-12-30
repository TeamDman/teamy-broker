package dev.teamy.broker.dummy;

import org.json.JSONObject;

public final class SigningPayloadTest {
    private static final String SHA_A = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    private static final String SHA_B = "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210";

    private static JSONObject validTier1Json() throws Exception {
        return new JSONObject()
            .put("tier", "privileged-service-update")
            .put("target_app", "teamy-mft-daemon")
            .put("artifact_name", "teamy-mft.exe")
            .put("artifact_path", "C:\\Temp\\teamy-mft.exe")
            .put("expected_sha256", SHA_A)
            .put("requesting_app", "teamy-broker-cli")
            .put("purpose", "Sign synthetic service update")
            .put("account", "synthetic-account")
            .put("pfx_secret_ref", "op://Synthetic/ServiceSigning/pfx_base64")
            .put("passphrase_secret_ref", "op://Synthetic/ServiceSigning/pfx_passphrase")
            .put("connected_process_id", 4242)
            .put("pfx_cached", Boolean.TRUE)
            .put("is_apk", Boolean.FALSE)
            .put("display_label", "teamy-software / Teamy Service Update Signing (pfx_base64)")
            .put("caller_chain", "pwsh.exe > teamy-broker.exe (PID 4242)")
            .put("max_grant_duration_seconds", 1800L);
    }

    private static JSONObject validApkJson() throws Exception {
        return new JSONObject()
            .put("tier", "app-code-signing")
            .put("target_app", "teamy-broker-android")
            .put("artifact_name", "teamy-broker-unsigned-aligned.apk")
            .put("artifact_path", "C:\\Temp\\teamy-broker-unsigned-aligned.apk")
            .put("expected_sha256", SHA_A)
            .put("requesting_app", "teamy-broker-android-release")
            .put("purpose", "Sign Android release APK")
            .put("account", "synthetic-account")
            .put("pfx_secret_ref", "op://Synthetic/AndroidSigning/keystore_base64")
            .put("passphrase_secret_ref", "op://Synthetic/AndroidSigning/keystore_passphrase")
            .put("connected_process_id", 5150)
            .put("pfx_cached", Boolean.FALSE)
            .put("is_apk", Boolean.TRUE)
            .put("apk_signing_alias", "teamy-broker-release")
            .put("apk_expected_signer_sha256", SHA_B)
            .put("max_grant_duration_seconds", 14400L);
    }

    private static JSONObject validLocalTlsJson() throws Exception {
        return new JSONObject()
            .put("tier", "local-tls-signing")
            .put("target_app", "teamy-downloader")
            .put("artifact_name", "localhost.crt")
            .put("artifact_path", "C:\\Temp\\localhost.crt")
            .put("requesting_app", "teamy-broker-cli")
            .put("purpose", "Issue local loopback TLS certificate")
            .put("account", "synthetic-account")
            .put("pfx_secret_ref", "op://Synthetic/RootCA/pfx_base64")
            .put("passphrase_secret_ref", "op://Synthetic/RootCA/pfx_passphrase")
            .put("connected_process_id", 6262)
            .put("pfx_cached", Boolean.TRUE)
            .put("is_apk", Boolean.FALSE)
            .put("tls_common_name", "localhost")
            .put("tls_sans", "DNS:localhost, IP:127.0.0.1, IP:::1")
            .put("tls_validity_days", 395)
            .put("tls_key_out_path", "C:\\Temp\\localhost.key")
            .put("tls_expected_ca_sha256", SHA_B)
            .put("display_label", "teamy-software / TeamDman Local Root CA (pfx_base64)")
            .put("caller_chain", "pwsh.exe > teamy-broker.exe (PID 6262)")
            .put("max_grant_duration_seconds", 0L);
    }

    private static void expectReject(JSONObject candidate, String label) {
        try {
            SigningPayload.fromJson(candidate);
            throw new AssertionError("expected rejection for: " + label);
        } catch (AssertionError failure) {
            throw failure;
        } catch (Exception expected) {
            // Expected rejection
        }
    }

    public static void main(String[] args) throws Exception {
        SigningPayload tier1 = SigningPayload.fromJson(validTier1Json());
        if (!tier1.isTier1() || !tier1.pfxCached || tier1.isApk) {
            throw new AssertionError("Tier 1 flags mismatch");
        }
        if (!tier1.expectedSha256.equals(SHA_A.toUpperCase(java.util.Locale.ROOT))) {
            throw new AssertionError("SHA-256 should normalize uppercase");
        }
        if (tier1.toString().contains("synthetic-account")) {
            throw new AssertionError("toString must redact metadata");
        }
        if (!tier1.equals(SigningPayload.fromJson(validTier1Json()))) {
            throw new AssertionError("equal payloads must match");
        }

        SigningPayload apk = SigningPayload.fromJson(validApkJson());
        if (apk.isTier1() || apk.isLocalTls() || !apk.isApk || apk.pfxCached) {
            throw new AssertionError("APK flags mismatch");
        }
        if (!"teamy-broker-release".equals(apk.apkSigningAlias)) {
            throw new AssertionError("APK alias mismatch");
        }

        SigningPayload tls = SigningPayload.fromJson(validLocalTlsJson());
        if (!tls.isLocalTls() || tls.isTier1() || tls.isApk || !tls.pfxCached) {
            throw new AssertionError("Local TLS flags mismatch");
        }
        if (tls.expectedSha256 != null) {
            throw new AssertionError("Local TLS expectedSha256 should be null");
        }
        if (!"localhost".equals(tls.tlsCommonName)
            || !"DNS:localhost, IP:127.0.0.1, IP:::1".equals(tls.tlsSans)
            || tls.tlsValidityDays != 395
            || !"C:\\Temp\\localhost.key".equals(tls.tlsKeyOutPath)
            || !SHA_B.toUpperCase(java.util.Locale.ROOT).equals(tls.tlsExpectedCaSha256)
            || !"LOCAL TLS CERTIFICATE (ROOT CA)".equals(tls.badgeText())) {
            throw new AssertionError("Local TLS fields mismatch");
        }
        if (tls.toString().contains("synthetic-account")) {
            throw new AssertionError("Local TLS toString must redact metadata");
        }
        if (!tls.equals(SigningPayload.fromJson(validLocalTlsJson()))) {
            throw new AssertionError("equal Local TLS payloads must match");
        }
        JSONObject tlsWithoutPin = validLocalTlsJson();
        tlsWithoutPin.put("tls_expected_ca_sha256", JSONObject.NULL);
        SigningPayload tlsUnpinned = SigningPayload.fromJson(tlsWithoutPin);
        if (tlsUnpinned.tlsExpectedCaSha256 != null) {
            throw new AssertionError("unpinned Local TLS expected CA SHA-256 should be null");
        }

        // Reject standard-secret tier, oversized cap, bad op:// ref, missing APK fields, non-APK with APK fields.
        expectReject(validTier1Json().put("tier", "standard-secret"), "standard-secret tier");
        expectReject(validTier1Json().put("max_grant_duration_seconds", 3600L), "Tier 1 cap > 1800s");
        expectReject(validApkJson().put("max_grant_duration_seconds", 86400L), "Tier 2 cap > 14400s");
        expectReject(validTier1Json().put("pfx_secret_ref", "https://not-op"), "non-op:// pfx ref");
        expectReject(validTier1Json().put("expected_sha256", "not-hex"), "bad sha256");
        expectReject(validApkJson().put("tier", "privileged-service-update"), "APK with Tier 1");
        JSONObject missingAlias = validApkJson();
        missingAlias.put("apk_signing_alias", JSONObject.NULL);
        expectReject(missingAlias, "APK missing alias");
        expectReject(validTier1Json().put("apk_signing_alias", "unexpected"), "non-APK with alias");
        expectReject(validTier1Json().put("purpose", "bad\nline"), "control char");

        // Local TLS strict rejection checks.
        expectReject(validLocalTlsJson().put("max_grant_duration_seconds", 600L), "Local TLS cap > 0");
        expectReject(validLocalTlsJson().put("expected_sha256", SHA_A), "Local TLS with artifact expected_sha256");
        expectReject(validLocalTlsJson().put("is_apk", Boolean.TRUE), "Local TLS marked is_apk");
        expectReject(validLocalTlsJson().put("tls_validity_days", 0), "Local TLS validity 0");
        expectReject(validLocalTlsJson().put("tls_validity_days", 398), "Local TLS validity 398");
        expectReject(validLocalTlsJson().put("tls_expected_ca_sha256", "bad-hex"), "Local TLS invalid CA sha256");
        JSONObject missingTlsCn = validLocalTlsJson();
        missingTlsCn.put("tls_common_name", JSONObject.NULL);
        expectReject(missingTlsCn, "Local TLS missing common name");
        JSONObject missingTlsKeyOut = validLocalTlsJson();
        missingTlsKeyOut.put("tls_key_out_path", JSONObject.NULL);
        expectReject(missingTlsKeyOut, "Local TLS missing key out");
        expectReject(validTier1Json().put("tls_common_name", "localhost"), "non-TLS with tls_common_name");
        expectReject(validTier1Json().put("tls_validity_days", 395), "non-TLS with tls_validity_days");

        System.out.println("SigningPayloadTest passed");
    }
}
