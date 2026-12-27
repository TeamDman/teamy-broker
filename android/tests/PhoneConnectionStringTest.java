package dev.teamy.broker.dummy;

public final class PhoneConnectionStringTest {
    public static void main(String[] args) throws Exception {
        String desktop = String.join(".", "100", "64", "0", "1");
        String phone = String.join(".", "100", "64", "0", "2");
        String canonical = PhoneConnectionString.PREFIX
            + "desktop=" + desktop
            + "&phone=" + phone
            + "&desktop_node=desktop-test&phone_node=phone-test";

        PrivatePhoneConfig parsed = PhoneConnectionString.parse(canonical);
        PrivatePhoneConfig expected = new PrivatePhoneConfig(desktop, phone, "desktop-test", "phone-test");
        if (!parsed.samePeer(expected)) {
            throw new AssertionError("canonical connection string mismatch");
        }
        if (!PhoneConnectionString.format(parsed).equals(canonical)) {
            throw new AssertionError("formatted URI mismatch");
        }

        String reordered = PhoneConnectionString.PREFIX
            + "phone_node=phone-test&phone=" + phone
            + "&desktop_node=desktop-test&desktop=" + desktop;
        if (!PhoneConnectionString.parse(reordered).samePeer(expected)) {
            throw new AssertionError("reordered connection string mismatch");
        }

        reject(null);
        reject("");
        reject("https://v1?desktop=" + desktop + "&phone=" + phone + "&desktop_node=a&phone_node=b");
        reject("teamy-broker-connect://v2?desktop=" + desktop + "&phone=" + phone + "&desktop_node=a&phone_node=b");
        reject("teamy-broker-connect://v1");
        reject("teamy-broker-connect://v1?");
        // Whitespace / newline / fragment
        reject(" " + canonical);
        reject(canonical + "\n");
        reject(canonical + "#frag");
        // Missing key
        reject(PhoneConnectionString.PREFIX + "desktop=" + desktop + "&phone=" + phone + "&desktop_node=a");
        // Extra unknown key
        reject(canonical + "&extra=1");
        // Duplicate key
        reject(PhoneConnectionString.PREFIX + "desktop=" + desktop + "&desktop=" + desktop + "&phone=" + phone + "&desktop_node=a");
        // Trailing ampersand
        reject(canonical + "&");
        // Empty value
        reject(PhoneConnectionString.PREFIX + "desktop=" + desktop + "&phone=" + phone + "&desktop_node=&phone_node=b");
        // Extra equals in value
        reject(PhoneConnectionString.PREFIX + "desktop=" + desktop + "&phone=" + phone + "&desktop_node=a=b&phone_node=c");
        // Identical desktop and phone IP
        reject(PhoneConnectionString.PREFIX + "desktop=" + desktop + "&phone=" + desktop + "&desktop_node=a&phone_node=b");
        // Non-CGNAT IP
        reject(PhoneConnectionString.PREFIX + "desktop=127.0.0.1&phone=" + phone + "&desktop_node=a&phone_node=b");
        // Invalid node ID
        reject(PhoneConnectionString.PREFIX + "desktop=" + desktop + "&phone=" + phone + "&desktop_node=bad/node&phone_node=b");
        // Non-ASCII
        reject(PhoneConnectionString.PREFIX + "desktop=" + desktop + "&phone=" + phone + "&desktop_node=priv\u00e9&phone_node=b");
    }

    private static void reject(String raw) {
        try {
            PhoneConnectionString.parse(raw);
            throw new AssertionError("invalid connection string accepted");
        } catch (AssertionError error) {
            throw error;
        } catch (Exception expected) {
            String msg = expected.getMessage();
            if (msg != null && (msg.contains("100.64") || msg.contains("desktop-test"))) {
                throw new AssertionError("error message leaked private input");
            }
        }
    }
}
