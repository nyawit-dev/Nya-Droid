package android.os;

import android.content.ClipboardManager;
import android.location.Location;
import android.location.LocationManager;
import android.net.ConnectivityManager;

/** Internal bridge between the device shell (host engine) and the
 *  framework system services the app reads.
 *
 *  The engine pushes shell state (simulated GPS, network mode,
 *  clipboard text) through the update* methods below; the public
 *  managers (LocationManager, ConnectivityManager, ClipboardManager)
 *  read from here and notify registered listeners. Clipboard text is
 *  transferred one UTF-16 code unit at a time because the host has no
 *  direct way to allocate a framework String; the version counter
 *  lets the engine tell its own pushes apart from app writes. */
public final class SystemServices {
    private SystemServices() {
    }

    // ---- location ----
    private static double latitude;
    private static double longitude;
    private static double altitude;
    private static float accuracy = 5f;
    private static int providerCode; // 0 = gps, 1 = network
    private static long locationTime;
    private static boolean hasLocation;

    // ---- network ----
    private static int networkType = ConnectivityManager.TYPE_WIFI;
    private static boolean networkConnected = true;
    private static boolean networkMetered;

    // ---- clipboard ----
    private static String clipboardText = "";
    private static long clipboardVersion;
    private static StringBuilder clipboardPending;

    // ---- manager singletons ----
    private static LocationManager locationManager;
    private static ConnectivityManager connectivityManager;
    private static ClipboardManager clipboardManager;

    public static LocationManager locationManager() {
        if (locationManager == null) {
            locationManager = new LocationManager();
        }
        return locationManager;
    }

    public static ConnectivityManager connectivityManager() {
        if (connectivityManager == null) {
            connectivityManager = new ConnectivityManager();
        }
        return connectivityManager;
    }

    public static ClipboardManager clipboardManager() {
        if (clipboardManager == null) {
            clipboardManager = new ClipboardManager();
        }
        return clipboardManager;
    }

    // ---- engine pushes ----

    public static void updateLocation(double lat, double lon, double alt,
                                      float acc, int provider, long timeMs) {
        latitude = lat;
        longitude = lon;
        altitude = alt;
        accuracy = acc;
        providerCode = provider;
        locationTime = timeMs;
        hasLocation = true;
        locationManager().notifyLocationChanged(currentLocation());
    }

    public static void updateNetwork(int type, boolean connected, boolean metered) {
        boolean wasConnected = networkConnected;
        networkType = type;
        networkConnected = connected;
        networkMetered = metered;
        if (wasConnected != connected) {
            connectivityManager().notifyConnectivityChanged(connected);
        }
    }

    public static void beginClipboardUpdate() {
        clipboardPending = new StringBuilder();
    }

    public static void appendClipboardChar(int codeUnit) {
        if (clipboardPending != null) {
            clipboardPending.append((char) codeUnit);
        }
    }

    /** Commit an engine-pushed clipboard value. Returns the new
     *  clipboard version so the engine can recognize its own write. */
    public static long commitClipboardUpdate() {
        if (clipboardPending != null) {
            clipboardText = clipboardPending.toString();
            clipboardPending = null;
            clipboardVersion++;
            clipboardManager().notifyPrimaryClipChanged();
        }
        return clipboardVersion;
    }

    // ---- reads used by the managers ----

    public static boolean hasLocation() {
        return hasLocation;
    }

    public static Location currentLocation() {
        Location loc = new Location(providerCode == 1
                ? LocationManager.NETWORK_PROVIDER
                : LocationManager.GPS_PROVIDER);
        loc.setLatitude(latitude);
        loc.setLongitude(longitude);
        loc.setAltitude(altitude);
        loc.setAccuracy(accuracy);
        loc.setTime(locationTime);
        return loc;
    }

    public static int networkType() {
        return networkType;
    }

    public static boolean networkConnected() {
        return networkConnected;
    }

    public static boolean networkMetered() {
        return networkMetered;
    }

    public static String clipboardText() {
        return clipboardText;
    }

    /** App-side clipboard write (ClipboardManager.setPrimaryClip). */
    public static void setClipboardText(String text) {
        clipboardText = text == null ? "" : text;
        clipboardVersion++;
        clipboardManager().notifyPrimaryClipChanged();
    }

    // ---- engine pull-back of app clipboard writes ----

    public static long clipboardVersion() {
        return clipboardVersion;
    }

    public static int clipboardLength() {
        return clipboardText.length();
    }

    public static int clipboardCharAt(int index) {
        return clipboardText.charAt(index);
    }
}
