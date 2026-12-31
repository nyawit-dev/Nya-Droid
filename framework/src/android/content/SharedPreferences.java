package android.content;

import java.util.HashMap;

/** Clean-room SharedPreferences store backed by an in-memory map per name
 *  with atomic apply()/commit() semantics via Editor. */
public class SharedPreferences {
    private static final HashMap<String, SharedPreferences> STORES =
            new HashMap<String, SharedPreferences>();

    private final HashMap<String, Object> values = new HashMap<String, Object>();

    private SharedPreferences() {
    }

    public static SharedPreferences open(String name) {
        String key = (name != null) ? name : "default";
        SharedPreferences existing = STORES.get(key);
        if (existing == null) {
            existing = new SharedPreferences();
            STORES.put(key, existing);
        }
        return existing;
    }

    public String getString(String key, String defValue) {
        Object v = values.get(key);
        return (v instanceof String) ? (String) v : defValue;
    }

    public int getInt(String key, int defValue) {
        Object v = values.get(key);
        return (v instanceof Integer) ? ((Integer) v).intValue() : defValue;
    }

    public boolean getBoolean(String key, boolean defValue) {
        Object v = values.get(key);
        return (v instanceof String) ? "true".equals(v) : defValue;
    }

    public boolean contains(String key) {
        return values.containsKey(key);
    }

    public Editor edit() {
        return new Editor(this);
    }

    public static class Editor {
        private final SharedPreferences prefs;
        private final java.util.ArrayList<String> keys = new java.util.ArrayList<String>();
        private final HashMap<String, Object> pending = new HashMap<String, Object>();
        private boolean clearAll = false;

        Editor(SharedPreferences prefs) {
            this.prefs = prefs;
        }

        private void track(String key, Object value) {
            keys.add(key);
            pending.put(key, value);
        }

        public Editor putString(String key, String value) {
            track(key, value);
            return this;
        }

        public Editor putInt(String key, int value) {
            track(key, Integer.valueOf(value));
            return this;
        }

        public Editor putBoolean(String key, boolean value) {
            track(key, value ? "true" : "false");
            return this;
        }

        public Editor remove(String key) {
            track(key, null);
            return this;
        }

        public Editor clear() {
            clearAll = true;
            return this;
        }

        public boolean commit() {
            apply();
            return true;
        }

        public void apply() {
            if (clearAll) {
                prefs.values.clear();
            }
            for (int i = 0; i < keys.size(); i++) {
                String k = keys.get(i);
                Object v = pending.get(k);
                if (v == null) {
                    prefs.values.remove(k);
                } else {
                    prefs.values.put(k, v);
                }
            }
        }
    }
}
