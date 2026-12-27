package dev.teamy.broker.dummy;

/**
 * Strict parser and formatter for the non-secret desktop-to-phone connection string:
 * {@code teamy-broker-connect://v1?desktop=<IP>&phone=<IP>&desktop_node=<NODE>&phone_node=<NODE>}
 *
 * <p>Carries only the four Tailscale peer-scope fields with zero keys, certificates, or secrets.
 */
final class PhoneConnectionString {
    static final String PREFIX = "teamy-broker-connect://v1?";
    private static final int MAX_LEN = 1024;

    private PhoneConnectionString() {}

    static PrivatePhoneConfig parse(String raw) throws Exception {
        if (raw == null || raw.isEmpty() || raw.length() > MAX_LEN) {
            throw new Exception("connection string rejected");
        }
        for (int i = 0; i < raw.length(); i++) {
            char ch = raw.charAt(i);
            if (ch <= 0x20 || ch >= 0x7F || ch == '#') {
                throw new Exception("connection string rejected");
            }
        }
        if (!raw.startsWith(PREFIX)) {
            throw new Exception("connection string must start with " + PREFIX);
        }
        String query = raw.substring(PREFIX.length());
        if (query.isEmpty()) {
            throw new Exception("connection string rejected");
        }
        String[] pairs = query.split("&", -1);
        if (pairs.length != 4) {
            throw new Exception("connection string rejected");
        }

        String desktop = null;
        String phone = null;
        String desktopNode = null;
        String phoneNode = null;

        for (String pair : pairs) {
            int eq = pair.indexOf('=');
            if (eq <= 0 || eq >= pair.length() - 1 || pair.indexOf('=', eq + 1) != -1) {
                throw new Exception("connection string rejected");
            }
            String key = pair.substring(0, eq);
            String value = pair.substring(eq + 1);
            switch (key) {
                case "desktop":
                    if (desktop != null) throw new Exception("duplicate parameter in connection string");
                    desktop = value;
                    break;
                case "phone":
                    if (phone != null) throw new Exception("duplicate parameter in connection string");
                    phone = value;
                    break;
                case "desktop_node":
                    if (desktopNode != null) throw new Exception("duplicate parameter in connection string");
                    desktopNode = value;
                    break;
                case "phone_node":
                    if (phoneNode != null) throw new Exception("duplicate parameter in connection string");
                    phoneNode = value;
                    break;
                default:
                    throw new Exception("unknown parameter in connection string");
            }
        }

        if (desktop == null || phone == null || desktopNode == null || phoneNode == null) {
            throw new Exception("missing required parameter in connection string");
        }
        return new PrivatePhoneConfig(desktop, phone, desktopNode, phoneNode);
    }

    static String format(PrivatePhoneConfig config) throws Exception {
        if (config == null) {
            throw new Exception("connection string rejected");
        }
        return PREFIX
            + "desktop=" + config.desktop
            + "&phone=" + config.phone
            + "&desktop_node=" + config.desktopNode
            + "&phone_node=" + config.phoneNode;
    }
}
