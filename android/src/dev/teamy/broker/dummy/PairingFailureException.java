package dev.teamy.broker.dummy;

import java.io.EOFException;
import java.io.IOException;
import java.net.ConnectException;
import java.net.NoRouteToHostException;
import java.net.SocketException;
import java.net.SocketTimeoutException;
import java.util.Locale;

/**
 * Redacted, actionable pairing failure carrying only fixed stage/category enums and a sanitized
 * exception simple class name. Raw exception text, causes, IPs, node IDs, keys, and comparison
 * codes never escape through this exception.
 */
final class PairingFailureException extends Exception {
    enum Stage {
        CONNECT,
        READ_BINDING,
        VERIFY_BINDING,
        UKEY2_HANDSHAKE,
        CONFIRM,
        ENROLL
    }

    enum Category {
        CONNECTION_REFUSED,
        TIMEOUT,
        REMOTE_CLOSED,
        BINDING_REJECTED,
        PROTOCOL_ERROR,
        NETWORK_UNAVAILABLE,
        IO_ERROR
    }

    final Stage stage;
    final Category category;
    final String exceptionClass;

    PairingFailureException(Stage stage, Category category, String exceptionClass) {
        super(stage.name() + "/" + category.name());
        this.stage = stage;
        this.category = category;
        this.exceptionClass = sanitizeClassName(exceptionClass);
    }

    static PairingFailureException from(Stage stage, Throwable error) {
        if (error instanceof PairingFailureException) {
            return (PairingFailureException) error;
        }
        return new PairingFailureException(stage, classify(stage, error), safeClassName(error));
    }

    static Category classify(Stage stage, Throwable error) {
        if (error instanceof PairingFailureException) {
            return ((PairingFailureException) error).category;
        }
        Category ioFallback = null;
        for (int depth = 0; error != null && depth < 8; depth++, error = error.getCause()) {
            if (error instanceof PairingFailureException) {
                return ((PairingFailureException) error).category;
            }
            if (error instanceof SocketTimeoutException) {
                return Category.TIMEOUT;
            }
            if (error instanceof EOFException) {
                return Category.REMOTE_CLOSED;
            }
            if (error instanceof NoRouteToHostException) {
                return Category.NETWORK_UNAVAILABLE;
            }
            if (error instanceof ConnectException) {
                String lower = lowerMessage(error);
                if (isNetworkUnreachable(lower)) {
                    return Category.NETWORK_UNAVAILABLE;
                }
                return Category.CONNECTION_REFUSED;
            }
            if (error instanceof SocketException) {
                String lower = lowerMessage(error);
                if (isConnectionRefused(lower)) {
                    return Category.CONNECTION_REFUSED;
                }
                if (isNetworkUnreachable(lower)) {
                    return Category.NETWORK_UNAVAILABLE;
                }
                if (isRemoteClosed(lower)) {
                    return Category.REMOTE_CLOSED;
                }
                if (ioFallback == null) {
                    ioFallback = Category.IO_ERROR;
                }
                continue;
            }
            if (error instanceof IOException) {
                if (ioFallback == null) {
                    ioFallback = Category.IO_ERROR;
                }
            }
        }
        if (ioFallback != null) {
            return ioFallback;
        }
        if (stage == Stage.VERIFY_BINDING) {
            return Category.BINDING_REJECTED;
        }
        return Category.PROTOCOL_ERROR;
    }

    String code() {
        return stage.name() + "/" + category.name();
    }

    String logLine() {
        return "Pairing failed: stage=" + stage.name()
            + " category=" + category.name()
            + " exception=" + exceptionClass;
    }

    String userMessage() {
        String tag = code();
        switch (category) {
            case CONNECTION_REFUSED:
                return "Desktop refused connection (" + tag
                    + ") — run `teamy-broker phone wizard` or `teamy-broker phone pair` on desktop.";
            case TIMEOUT:
                return "Timed out reaching desktop over Tailscale (" + tag
                    + ") — check Tailscale status and Windows Firewall port 43188.";
            case REMOTE_CLOSED:
                if (stage == Stage.CONFIRM || stage == Stage.ENROLL) {
                    return "Desktop closed connection during enrollment (" + tag
                        + ") — inspect `teamy-broker phone status` on desktop; revoke and re-pair if incomplete.";
                }
                return "Desktop accepted then closed connection immediately (" + tag
                    + ") — inspect `teamy-broker phone status` on desktop (ensure `pairing/` runtime is installed).";
            case BINDING_REJECTED:
                return "Desktop pairing binding mismatch (" + tag
                    + ") — re-paste the connection string from desktop.";
            case NETWORK_UNAVAILABLE:
                return "Tailscale network unavailable (" + tag
                    + ") — check Tailscale connection on phone and desktop.";
            case PROTOCOL_ERROR:
                if (stage == Stage.ENROLL) {
                    return "Enrollment protocol failed (" + tag
                        + ") — inspect `teamy-broker phone status` on desktop; revoke and re-pair if incomplete.";
                }
                return "Pairing protocol error (" + tag
                    + ") — ensure desktop and Android app versions match and retry.";
            case IO_ERROR:
            default:
                return "Network I/O error during pairing (" + tag
                    + ") — check Tailscale connection and retry.";
        }
    }

    private static String safeClassName(Throwable error) {
        if (error == null) {
            return "Unknown";
        }
        return sanitizeClassName(error.getClass().getSimpleName());
    }

    private static String sanitizeClassName(String raw) {
        if (raw == null || raw.isEmpty() || raw.length() > 64) {
            return "Exception";
        }
        for (int i = 0; i < raw.length(); i++) {
            char c = raw.charAt(i);
            boolean allowed = (c >= 'A' && c <= 'Z')
                || (c >= 'a' && c <= 'z')
                || (c >= '0' && c <= '9')
                || c == '_'
                || c == '$';
            if (!allowed) {
                return "Exception";
            }
        }
        return raw;
    }

    private static String lowerMessage(Throwable error) {
        String message = error.getMessage();
        return message == null ? "" : message.toLowerCase(Locale.ROOT);
    }

    private static boolean isConnectionRefused(String lower) {
        return lower.contains("econnrefused") || lower.contains("connection refused");
    }

    private static boolean isNetworkUnreachable(String lower) {
        return lower.contains("enetunreach")
            || lower.contains("ehostunreach")
            || lower.contains("network is unreachable")
            || lower.contains("no route to host");
    }

    private static boolean isRemoteClosed(String lower) {
        return lower.contains("econnreset")
            || lower.contains("connection reset")
            || lower.contains("broken pipe")
            || lower.contains("epipe")
            || lower.contains("econnaborted")
            || lower.contains("connection abort");
    }
}
