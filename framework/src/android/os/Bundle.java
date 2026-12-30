package android.os;

import java.util.HashMap;

public class Bundle {
    private final HashMap<String, Object> map = new HashMap<String, Object>();

    public Bundle() {
    }

    public void putString(String key, String value) {
        map.put(key, value);
    }

    public String getString(String key) {
        Object v = map.get(key);
        return v == null ? null : (String) v;
    }

    public void putInt(String key, int value) {
        map.put(key, Integer.valueOf(value));
    }

    public int getInt(String key, int defaultValue) {
        Object v = map.get(key);
        return v == null ? defaultValue : ((Integer) v).intValue();
    }

    public boolean containsKey(String key) {
        return map.containsKey(key);
    }
}
