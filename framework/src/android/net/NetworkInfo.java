package android.net;

/** Snapshot of one network's state (Wi-Fi, mobile, or none). */
public class NetworkInfo {
    private final int type;
    private final boolean connected;

    public NetworkInfo(int type, boolean connected) {
        this.type = type;
        this.connected = connected;
    }

    /** ConnectivityManager.TYPE_WIFI / TYPE_MOBILE, or -1 for none. */
    public int getType() {
        return type;
    }

    public String getTypeName() {
        if (type == ConnectivityManager.TYPE_WIFI) {
            return "WIFI";
        }
        if (type == ConnectivityManager.TYPE_MOBILE) {
            return "MOBILE";
        }
        return "NONE";
    }

    public boolean isConnected() {
        return connected;
    }

    public boolean isAvailable() {
        return connected;
    }

    public boolean isConnectedOrConnecting() {
        return connected;
    }
}
