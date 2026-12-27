package dev.teamy.broker.dummy;

import android.os.Build;
import android.security.keystore.KeyGenParameterSpec;
import android.security.keystore.KeyInfo;
import android.security.keystore.KeyProperties;
import android.util.Base64;
import java.math.BigInteger;
import java.nio.charset.StandardCharsets;
import java.security.KeyFactory;
import java.security.KeyPairGenerator;
import java.security.KeyStore;
import java.security.MessageDigest;
import java.security.PrivateKey;
import java.security.PublicKey;
import java.security.SecureRandom;
import java.security.Signature;
import java.security.cert.Certificate;
import java.security.spec.ECGenParameterSpec;
import java.util.Arrays;
import java.util.Date;
import java.util.Locale;
import javax.security.auth.x500.X500Principal;

/** Non-exportable Android Keystore ECDSA P-256 hardware co-signer for privileged service updates. */
final class PhoneCosigner {
    private static KeyStore openStore() throws Exception {
        KeyStore store = KeyStore.getInstance("AndroidKeyStore");
        store.load(null);
        return store;
    }

    private static synchronized KeyStore ensureKey() throws Exception {
        CosignerKeyPolicy.alias(CosignerKeyPolicy.ALIAS);
        KeyStore store = openStore();
        if (!store.containsAlias(CosignerKeyPolicy.ALIAS)) {
            KeyPairGenerator generator = KeyPairGenerator.getInstance(
                KeyProperties.KEY_ALGORITHM_EC,
                "AndroidKeyStore"
            );
            KeyGenParameterSpec.Builder spec = new KeyGenParameterSpec.Builder(
                CosignerKeyPolicy.ALIAS,
                KeyProperties.PURPOSE_SIGN | KeyProperties.PURPOSE_VERIFY
            )
                .setAlgorithmParameterSpec(new ECGenParameterSpec("secp256r1"))
                .setDigests(CosignerKeyPolicy.digests())
                .setCertificateSubject(new X500Principal("CN=Phone update co-signer identity"))
                .setCertificateSerialNumber(new BigInteger(128, new SecureRandom()).add(BigInteger.ONE))
                .setCertificateNotBefore(new Date(System.currentTimeMillis() - 86400000L))
                .setCertificateNotAfter(new Date(System.currentTimeMillis() + 315360000000L));
            if (Build.VERSION.SDK_INT >= 28) {
                spec.setUnlockedDeviceRequired(true);
            }
            generator.initialize(spec.build());
            generator.generateKeyPair();
            store = openStore();
        }
        requireCosignerKey(store);
        return store;
    }

    private static void requireCosignerKey(KeyStore store) throws Exception {
        PrivateKey key = (PrivateKey) store.getKey(CosignerKeyPolicy.ALIAS, null);
        Certificate cert = store.getCertificate(CosignerKeyPolicy.ALIAS);
        if (key == null || cert == null) {
            throw new Exception("Co-signer key unavailable");
        }
        KeyInfo info = KeyFactory.getInstance("EC", "AndroidKeyStore")
            .getKeySpec(key, KeyInfo.class);
        CosignerKeyPolicy.require(info.isInsideSecureHardware(), info.getDigests());
        byte[] probe = "teamy-broker/update-cosigner/self-test/v1".getBytes(StandardCharsets.UTF_8);
        byte[] signed = null;
        try {
            Signature sign = Signature.getInstance("SHA256withECDSA");
            sign.initSign(key);
            sign.update(probe);
            signed = sign.sign();
            Signature verify = Signature.getInstance("SHA256withECDSA");
            verify.initVerify(cert.getPublicKey());
            verify.update(probe);
            if (!verify.verify(signed)) {
                throw new Exception("Co-signer key self-test rejected");
            }
        } finally {
            if (signed != null) {
                Arrays.fill(signed, (byte) 0);
            }
        }
    }

    static String spkiBase64() throws Exception {
        KeyStore store = ensureKey();
        Certificate cert = store.getCertificate(CosignerKeyPolicy.ALIAS);
        PublicKey publicKey = cert == null ? null : cert.getPublicKey();
        byte[] encoded = publicKey == null ? null : publicKey.getEncoded();
        if (encoded == null || encoded.length == 0) {
            throw new Exception("Co-signer public key unavailable");
        }
        return Base64.encodeToString(encoded, Base64.NO_WRAP);
    }

    static String spkiFingerprintHex() throws Exception {
        KeyStore store = ensureKey();
        Certificate cert = store.getCertificate(CosignerKeyPolicy.ALIAS);
        PublicKey publicKey = cert == null ? null : cert.getPublicKey();
        byte[] encoded = publicKey == null ? null : publicKey.getEncoded();
        if (encoded == null || encoded.length == 0) {
            throw new Exception("Co-signer public key unavailable");
        }
        byte[] digest = MessageDigest.getInstance("SHA-256").digest(encoded);
        StringBuilder hex = new StringBuilder(64);
        for (byte b : digest) {
            hex.append(String.format(Locale.ROOT, "%02x", b & 0xff));
        }
        return hex.toString();
    }

    static synchronized String signManifestBase64(UpdateManifestPayload manifest) throws Exception {
        if (manifest == null) {
            throw new Exception("Update manifest required");
        }
        KeyStore store = ensureKey();
        PrivateKey key = (PrivateKey) store.getKey(CosignerKeyPolicy.ALIAS, null);
        Certificate cert = store.getCertificate(CosignerKeyPolicy.ALIAS);
        if (key == null || cert == null) {
            throw new Exception("Co-signer key unavailable");
        }
        byte[] payload = manifest.canonicalBytes();
        Signature sign = Signature.getInstance("SHA256withECDSA");
        sign.initSign(key);
        sign.update(payload);
        byte[] derSignature = sign.sign();
        Signature verify = Signature.getInstance("SHA256withECDSA");
        verify.initVerify(cert.getPublicKey());
        verify.update(payload);
        if (!verify.verify(derSignature)) {
            throw new Exception("Co-signature self-verification failed");
        }
        return Base64.encodeToString(derSignature, Base64.NO_WRAP);
    }

    static synchronized void deleteKey() throws Exception {
        KeyStore store = openStore();
        if (store.containsAlias(CosignerKeyPolicy.ALIAS)) {
            store.deleteEntry(CosignerKeyPolicy.ALIAS);
        }
    }
}
