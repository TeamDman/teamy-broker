package dev.teamy.broker.dummy;

import java.nio.ByteBuffer;
import java.nio.CharBuffer;
import java.nio.charset.StandardCharsets;
import java.util.Arrays;

/** Owns bounded, zeroizable UTF-8 passphrase and optional encrypted PFX base64 bytes for signing supply. */
final class SigningSupplyInput implements AutoCloseable {
    static final int MAX_PASSPHRASE_BYTES = 4096;
    static final int MAX_PFX_BASE64_BYTES = 24 * 1024;

    private byte[] passphrase;
    private byte[] pfxBase64;

    SigningSupplyInput(CharSequence passphraseText, CharSequence pfxText, boolean requirePfx) throws Exception {
        boolean succeeded = false;
        try {
            passphrase = encodeBounded(passphraseText, MAX_PASSPHRASE_BYTES, "passphrase");
            boolean hasPfx = pfxText != null && pfxText.length() > 0;
            if (requirePfx && !hasPfx) {
                throw new Exception("PFX base64 required when not cached on desktop");
            }
            if (hasPfx) {
                pfxBase64 = encodeBounded(pfxText, MAX_PFX_BASE64_BYTES, "PFX base64");
            }
            succeeded = true;
        } finally {
            if (!succeeded) {
                close();
            }
        }
    }

    private static byte[] encodeBounded(CharSequence text, int maxBytes, String label) throws Exception {
        if (text == null || text.length() == 0 || text.length() > maxBytes) {
            throw new Exception(label + " size rejected");
        }
        char[] chars = new char[text.length()];
        for (int i = 0; i < chars.length; i++) {
            chars[i] = text.charAt(i);
        }
        ByteBuffer encoded = null;
        try {
            encoded = StandardCharsets.UTF_8.newEncoder().encode(CharBuffer.wrap(chars));
            if (encoded.remaining() == 0 || encoded.remaining() > maxBytes) {
                throw new Exception(label + " size rejected");
            }
            byte[] bytes = new byte[encoded.remaining()];
            encoded.get(bytes);
            return bytes;
        } finally {
            Arrays.fill(chars, '\0');
            if (encoded != null && encoded.hasArray()) {
                Arrays.fill(encoded.array(), (byte) 0);
            }
        }
    }

    byte[] takePassphrase() {
        byte[] result = passphrase;
        passphrase = null;
        return result;
    }

    byte[] takePfxBase64() {
        byte[] result = pfxBase64;
        pfxBase64 = null;
        return result;
    }

    @Override
    public void close() {
        if (passphrase != null) {
            Arrays.fill(passphrase, (byte) 0);
            passphrase = null;
        }
        if (pfxBase64 != null) {
            Arrays.fill(pfxBase64, (byte) 0);
            pfxBase64 = null;
        }
    }

    @Override
    public String toString() {
        return "SigningSupplyInput([redacted])";
    }
}
