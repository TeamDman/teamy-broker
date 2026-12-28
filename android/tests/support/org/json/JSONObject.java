package org.json;

import java.util.LinkedHashMap;
import java.util.Map;

/** Minimal host-test stub matching Android's org.json.JSONObject; never included in APK builds. */
public class JSONObject {
    public static final Object NULL = new Object();

    private final Map<String, Object> fields = new LinkedHashMap<>();

    public JSONObject() {}

    public int length() {
        return fields.size();
    }

    public boolean has(String name) {
        return fields.containsKey(name);
    }

    public boolean isNull(String name) {
        Object value = fields.get(name);
        return value == null || value == NULL;
    }

    public Object get(String name) throws JSONException {
        if (!fields.containsKey(name)) {
            throw new JSONException("No value for " + name);
        }
        return fields.get(name);
    }

    public JSONObject put(String name, Object value) throws JSONException {
        if (name == null) {
            throw new JSONException("Null key");
        }
        if (value == null) {
            fields.remove(name);
        } else {
            fields.put(name, value);
        }
        return this;
    }

    public JSONObject put(String name, int value) throws JSONException {
        return put(name, Integer.valueOf(value));
    }

    public JSONObject put(String name, long value) throws JSONException {
        return put(name, Long.valueOf(value));
    }

    public JSONObject put(String name, boolean value) throws JSONException {
        return put(name, Boolean.valueOf(value));
    }

    public java.util.Iterator<String> keys() {
        return fields.keySet().iterator();
    }
}
