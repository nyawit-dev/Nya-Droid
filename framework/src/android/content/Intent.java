package android.content;

import java.util.HashMap;

/** Clean-room Android Intent supporting explicit components, actions,
 *  data URIs, and typed extras for Activity navigation and system intents. */
public class Intent {
    public static final String ACTION_MAIN = "android.intent.action.MAIN";
    public static final String ACTION_VIEW = "android.intent.action.VIEW";
    public static final String ACTION_SEND = "android.intent.action.SEND";

    private String action;
    private String dataUri;
    private String componentClass;
    private final HashMap<String, Object> extras = new HashMap<String, Object>();

    public Intent() {
    }

    public Intent(String action) {
        this.action = action;
    }

    public Intent(String action, String dataUri) {
        this.action = action;
        this.dataUri = dataUri;
    }

    public Intent(Context packageContext, Class<?> cls) {
        if (cls != null) {
            this.componentClass = cls.getName();
        }
    }

    public String getAction() {
        return action;
    }

    public Intent setAction(String action) {
        this.action = action;
        return this;
    }

    public String getDataString() {
        return dataUri;
    }

    public Intent setDataString(String uri) {
        this.dataUri = uri;
        return this;
    }

    public String getComponentClass() {
        return componentClass;
    }

    public Intent setClassName(String className) {
        this.componentClass = className;
        return this;
    }

    public Intent putExtra(String name, String value) {
        extras.put(name, value);
        return this;
    }

    public Intent putExtra(String name, int value) {
        extras.put(name, Integer.valueOf(value));
        return this;
    }

    public Intent putExtra(String name, boolean value) {
        extras.put(name, value ? "true" : "false");
        return this;
    }

    public String getStringExtra(String name) {
        Object v = extras.get(name);
        return (v instanceof String) ? (String) v : null;
    }

    public int getIntExtra(String name, int defaultValue) {
        Object v = extras.get(name);
        return (v instanceof Integer) ? ((Integer) v).intValue() : defaultValue;
    }

    public boolean getBooleanExtra(String name, boolean defaultValue) {
        Object v = extras.get(name);
        if (v instanceof String) {
            return "true".equals(v);
        }
        return defaultValue;
    }
}
