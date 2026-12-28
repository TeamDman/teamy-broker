package dev.teamy.broker.dummy;

import android.content.Context;
import dev.teamy.broker.pairing.Frames;
import java.io.DataOutputStream;
import java.nio.charset.StandardCharsets;
import java.util.Arrays;
import javax.net.ssl.SSLSocket;
import org.json.JSONObject;

/** Standard TLS 1.3 mTLS; fresh session/strict sequence and an explicit operation allowlist. */
final class PhoneConnection implements AutoCloseable {
    private final java.util.concurrent.ScheduledExecutorService timer;
    private final SSLSocket socket;
    private OperationDeadline deadline(long milliseconds) {
        return new OperationDeadline(
            (action, delay) -> {
                java.util.concurrent.ScheduledFuture<?> ticket = timer.schedule(action, delay, java.util.concurrent.TimeUnit.MILLISECONDS);
                return () -> ticket.cancel(false);
            },
            milliseconds,
            this::close
        );
    }
    private final SocketOwner owner;
    private final String session;
    private long sequence;
    final JSONObject hello;

    PhoneConnection(Context context, SocketOwner owner) throws Exception {
        this.owner = owner;
        socket = PhoneIdentity.createSocket(context);
        if (!owner.install(socket)) throw new Exception("approval connection cancelled");
        timer = java.util.concurrent.Executors.newSingleThreadScheduledExecutor();
        OperationDeadline limit = deadline(PhoneTiming.CONNECT_MS);
        ConnectionFailure.Phase phase = ConnectionFailure.Phase.TCP_CONNECT;
        try {
            PrivatePhoneConfig profile = PhoneConfigStore.load(context);
            socket.connect(new java.net.InetSocketAddress(profile.desktop, PrivatePhoneConfig.PORT), PhoneTiming.TCP_MS);
            phase = ConnectionFailure.Phase.TLS_HANDSHAKE;
            socket.startHandshake();
            phase = ConnectionFailure.Phase.HELLO_READ;
            hello = read();
            phase = ConnectionFailure.Phase.HELLO_VALIDATION;
            session = hello.getString("session_id");
            java.util.UUID.fromString(session);
            validate(hello, 0);
        } catch (Exception error) {
            close();
            throw new ConnectionFailure(phase, limit.expired() ? ConnectionFailure.Category.TIMEOUT : ConnectionFailure.classify(error));
        } finally {
            limit.close();
        }
    }

    private JSONObject read() throws Exception {
        byte[] bytes = Frames.read(socket.getInputStream());
        try {
            if (bytes.length > 16384) throw new Exception("oversized metadata");
            return new JSONObject(new String(bytes, StandardCharsets.UTF_8));
        } finally {
            Arrays.fill(bytes, (byte) 0);
        }
    }

    private void validate(JSONObject reply, long expected) throws Exception {
        if (reply.length() != 6
            || reply.getInt("version") != 1
            || !reply.getString("scope").equals(PhoneIdentity.SCOPE)
            || !reply.getString("session_id").equals(session)
            || reply.getLong("sequence") != expected) {
            throw new Exception("approval protocol rejected");
        }
    }

    JSONObject exchange(String id, String decision) throws Exception {
        return exchange(id, decision, null, null);
    }

    JSONObject exchange(String id, String decision, byte[] value) throws Exception {
        return exchange(id, decision, value, null);
    }

    JSONObject exchange(String id, String decision, byte[] value, Long durationSeconds) throws Exception {
        long next = Math.addExact(sequence, 1);
        String operation = value != null ? "supply" : id == null ? "poll" : "decide";
        JSONObject request = new JSONObject()
            .put("version", 1)
            .put("scope", PhoneIdentity.SCOPE)
            .put("session_id", session)
            .put("sequence", next)
            .put("operation", operation)
            .put("request_id", id == null ? JSONObject.NULL : id)
            .put("decision", decision == null ? JSONObject.NULL : decision);
        if (durationSeconds != null && "decide".equals(operation) && "approve".equals(decision)) {
            request.put("duration_seconds", durationSeconds.longValue());
        }
        return sendRequest(request, next, value, null);
    }

    JSONObject extend(String id) throws Exception {
        if (id == null) {
            throw new Exception("extend request ID required");
        }
        long next = Math.addExact(sequence, 1);
        JSONObject request = new JSONObject()
            .put("version", 1)
            .put("scope", PhoneIdentity.SCOPE)
            .put("session_id", session)
            .put("sequence", next)
            .put("operation", "extend")
            .put("request_id", id)
            .put("decision", JSONObject.NULL);
        return sendRequest(request, next, null, null);
    }

    JSONObject supplySigning(String id, byte[] passphrase, byte[] pfxBase64, Long durationSeconds) throws Exception {
        try {
            if (id == null || passphrase == null || passphrase.length == 0 || passphrase.length > SigningSupplyInput.MAX_PASSPHRASE_BYTES) {
                throw new Exception("signing passphrase rejected");
            }
            if (pfxBase64 != null && (pfxBase64.length == 0 || pfxBase64.length > SigningSupplyInput.MAX_PFX_BASE64_BYTES)) {
                throw new Exception("signing PFX size rejected");
            }
            long next = Math.addExact(sequence, 1);
            JSONObject request = new JSONObject()
                .put("version", 1)
                .put("scope", PhoneIdentity.SCOPE)
                .put("session_id", session)
                .put("sequence", next)
                .put("operation", "supply-signing")
                .put("request_id", id)
                .put("decision", JSONObject.NULL)
                .put("includes_pfx", pfxBase64 != null);
            if (durationSeconds != null) {
                request.put("duration_seconds", durationSeconds.longValue());
            }
            return sendRequest(request, next, passphrase, pfxBase64);
        } catch (Exception error) {
            if (passphrase != null) Arrays.fill(passphrase, (byte) 0);
            if (pfxBase64 != null) Arrays.fill(pfxBase64, (byte) 0);
            throw error;
        }
    }

    JSONObject registerCosigner(String spkiB64) throws Exception {
        if (spkiB64 == null || spkiB64.isEmpty()) throw new Exception("cosigner SPKI rejected");
        long next = Math.addExact(sequence, 1);
        JSONObject request = new JSONObject()
            .put("version", 1)
            .put("scope", PhoneIdentity.SCOPE)
            .put("session_id", session)
            .put("sequence", next)
            .put("operation", "register-cosigner")
            .put("request_id", JSONObject.NULL)
            .put("decision", JSONObject.NULL)
            .put("cosigner_spki_b64", spkiB64);
        return sendRequest(request, next, null, null);
    }

    JSONObject cosign(String id, String decision, String cosignatureB64) throws Exception {
        if (id == null || !("approve".equals(decision) || "deny".equals(decision) || "cancel".equals(decision))) {
            throw new Exception("cosign decision rejected");
        }
        boolean approve = "approve".equals(decision);
        if (approve && (cosignatureB64 == null || cosignatureB64.isEmpty())) {
            throw new Exception("cosignature required");
        }
        if (!approve && cosignatureB64 != null) {
            throw new Exception("unexpected cosignature");
        }
        long next = Math.addExact(sequence, 1);
        JSONObject request = new JSONObject()
            .put("version", 1)
            .put("scope", PhoneIdentity.SCOPE)
            .put("session_id", session)
            .put("sequence", next)
            .put("operation", "cosign")
            .put("request_id", id)
            .put("decision", decision);
        if (approve) {
            request.put("cosignature_b64", cosignatureB64);
        }
        return sendRequest(request, next, null, null);
    }

    private static void writeBoundedBinaryFrame(java.io.OutputStream output, byte[] data, int maxBytes) throws Exception {
        if (data.length < 1 || data.length > maxBytes) {
            throw new Exception("bounded frame rejected");
        }
        DataOutputStream stream = new DataOutputStream(output);
        stream.writeInt(data.length);
        stream.write(data);
        stream.flush();
    }

    private JSONObject sendRequest(JSONObject request, long next, byte[] primarySecret, byte[] secondaryPfx) throws Exception {
        byte[] bytes = null;
        OperationDeadline limit = null, outbound = null;
        ConnectionFailure.Phase phase = ConnectionFailure.Phase.EXCHANGE_WRITE;
        try {
            limit = deadline(PhoneTiming.EXCHANGE_MS);
            socket.setSoTimeout(PhoneTiming.EXCHANGE_MS);
            bytes = request.toString().getBytes(StandardCharsets.UTF_8);
            outbound = deadline(PhoneTiming.OUTBOUND_MS);
            try {
                Frames.write(socket.getOutputStream(), bytes);
                if (primarySecret != null) {
                    Frames.write(socket.getOutputStream(), primarySecret);
                }
                if (secondaryPfx != null) {
                    writeBoundedBinaryFrame(socket.getOutputStream(), secondaryPfx, SigningSupplyInput.MAX_PFX_BASE64_BYTES);
                }
            } finally {
                outbound.close();
            }
            phase = ConnectionFailure.Phase.EXCHANGE_READ;
            JSONObject reply = read();
            phase = ConnectionFailure.Phase.REPLY_VALIDATION;
            validate(reply, next);
            sequence = next;
            return reply;
        } catch (Exception error) {
            boolean expired = (limit != null && limit.expired()) || (outbound != null && outbound.expired());
            close();
            throw new ConnectionFailure(phase, expired ? ConnectionFailure.Category.TIMEOUT : ConnectionFailure.classify(error));
        } finally {
            if (limit != null) limit.close();
            if (outbound != null) outbound.close();
            if (bytes != null) Arrays.fill(bytes, (byte) 0);
            if (primarySecret != null) Arrays.fill(primarySecret, (byte) 0);
            if (secondaryPfx != null) Arrays.fill(secondaryPfx, (byte) 0);
        }
    }

    public void close() {
        try { socket.close(); } catch (Exception ignored) {}
        timer.shutdownNow();
        owner.release(socket);
    }

    public String toString() {
        return "PhoneConnection([no-vault])";
    }
}
