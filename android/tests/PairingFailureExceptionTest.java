package dev.teamy.broker.dummy;

import java.io.EOFException;
import java.io.IOException;
import java.net.ConnectException;
import java.net.NoRouteToHostException;
import java.net.SocketException;
import java.net.SocketTimeoutException;

public final class PairingFailureExceptionTest {
    private static final String HOSTILE_IP = "198.51.100.77";
    private static final String HOSTILE_NODE = "node-secret-9876";
    private static final String HOSTILE_CODE = "ABCD 1234 DCBA 5678";
    private static final String HOSTILE_KEY = "PRIVATE-KEY-SENTINEL";

    private static void assertRedacted(PairingFailureException failure) {
        if (failure.getCause() != null) {
            throw new AssertionError("raw cause leaked");
        }
        String[] outputs = {
            failure.getMessage(),
            failure.toString(),
            failure.logLine(),
            failure.userMessage()
        };
        String[] forbidden = {HOSTILE_IP, HOSTILE_NODE, HOSTILE_CODE, HOSTILE_KEY};
        for (String out : outputs) {
            if (out == null || out.isEmpty()) {
                throw new AssertionError("empty diagnostic text");
            }
            for (String secret : forbidden) {
                if (out.contains(secret)) {
                    throw new AssertionError("sensitive value leaked in diagnostic output: " + out);
                }
            }
        }
    }

    public static void main(String[] args) {
        PairingFailureException refused = PairingFailureException.from(
            PairingFailureException.Stage.CONNECT,
            new ConnectException("failed to connect to /" + HOSTILE_IP + " (port 43188): ECONNREFUSED " + HOSTILE_NODE)
        );
        if (refused.stage != PairingFailureException.Stage.CONNECT
            || refused.category != PairingFailureException.Category.CONNECTION_REFUSED
            || !refused.exceptionClass.equals("ConnectException")
            || !refused.userMessage().contains("phone wizard")
            || !refused.logLine().contains("stage=CONNECT category=CONNECTION_REFUSED exception=ConnectException")) {
            throw new AssertionError("connection refused classification failed: " + refused.logLine());
        }
        assertRedacted(refused);

        PairingFailureException timeout = PairingFailureException.from(
            PairingFailureException.Stage.CONNECT,
            new SocketTimeoutException("connect timed out to " + HOSTILE_IP + " " + HOSTILE_KEY)
        );
        if (timeout.category != PairingFailureException.Category.TIMEOUT
            || !timeout.userMessage().contains("43188")
            || !timeout.userMessage().contains("Tailscale")) {
            throw new AssertionError("timeout classification failed");
        }
        assertRedacted(timeout);

        PairingFailureException remoteClosedEof = PairingFailureException.from(
            PairingFailureException.Stage.READ_BINDING,
            new EOFException("EOF from " + HOSTILE_IP + " " + HOSTILE_CODE)
        );
        if (remoteClosedEof.stage != PairingFailureException.Stage.READ_BINDING
            || remoteClosedEof.category != PairingFailureException.Category.REMOTE_CLOSED
            || !remoteClosedEof.userMessage().contains("pairing/")
            || !remoteClosedEof.userMessage().contains("phone status")) {
            throw new AssertionError("remote closed EOF classification failed: " + remoteClosedEof.userMessage());
        }
        assertRedacted(remoteClosedEof);

        PairingFailureException remoteClosedReset = PairingFailureException.from(
            PairingFailureException.Stage.UKEY2_HANDSHAKE,
            new SocketException("Connection reset by " + HOSTILE_IP)
        );
        if (remoteClosedReset.category != PairingFailureException.Category.REMOTE_CLOSED) {
            throw new AssertionError("connection reset classification failed");
        }
        assertRedacted(remoteClosedReset);

        PairingFailureException networkDown = PairingFailureException.from(
            PairingFailureException.Stage.CONNECT,
            new NoRouteToHostException("No route to " + HOSTILE_IP)
        );
        if (networkDown.category != PairingFailureException.Category.NETWORK_UNAVAILABLE) {
            throw new AssertionError("network unavailable classification failed");
        }
        assertRedacted(networkDown);

        PairingFailureException connectNetUnreach = PairingFailureException.from(
            PairingFailureException.Stage.CONNECT,
            new ConnectException("ENETUNREACH (Network is unreachable) " + HOSTILE_IP)
        );
        if (connectNetUnreach.category != PairingFailureException.Category.NETWORK_UNAVAILABLE) {
            throw new AssertionError("ENETUNREACH classification failed");
        }
        assertRedacted(connectNetUnreach);

        PairingFailureException bindingMismatch = PairingFailureException.from(
            PairingFailureException.Stage.VERIFY_BINDING,
            new IllegalStateException("node mismatch " + HOSTILE_NODE + " " + HOSTILE_CODE)
        );
        if (bindingMismatch.category != PairingFailureException.Category.BINDING_REJECTED
            || !bindingMismatch.userMessage().contains("connection string")) {
            throw new AssertionError("binding rejected classification failed");
        }
        assertRedacted(bindingMismatch);

        PairingFailureException protocolFailure = PairingFailureException.from(
            PairingFailureException.Stage.ENROLL,
            new RuntimeException("bad frame " + HOSTILE_KEY)
        );
        if (protocolFailure.category != PairingFailureException.Category.PROTOCOL_ERROR
            || !protocolFailure.userMessage().contains("phone status")) {
            throw new AssertionError("protocol error classification failed");
        }
        assertRedacted(protocolFailure);

        PairingFailureException ioFailure = PairingFailureException.from(
            PairingFailureException.Stage.CONFIRM,
            new IOException("stream broken " + HOSTILE_IP)
        );
        if (ioFailure.category != PairingFailureException.Category.IO_ERROR) {
            throw new AssertionError("IO error classification failed");
        }
        assertRedacted(ioFailure);

        // Passing an existing PairingFailureException must preserve stage and category verbatim.
        PairingFailureException preserved = PairingFailureException.from(
            PairingFailureException.Stage.UKEY2_HANDSHAKE,
            bindingMismatch
        );
        if (preserved != bindingMismatch || preserved.stage != PairingFailureException.Stage.VERIFY_BINDING) {
            throw new AssertionError("existing PairingFailureException was overwritten");
        }

        System.out.println("PairingFailureException classification and redaction contract passed");
    }
}
