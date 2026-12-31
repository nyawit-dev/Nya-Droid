package android.content;

import android.content.res.Resources;
import android.os.SystemServices;

/** Minimal context. Resources come from the host APK table; system
 *  services (location, connectivity, clipboard) are backed by the
 *  device shell state the engine pushes into SystemServices. */
public class Context {
    public static final String LOCATION_SERVICE = "location";
    public static final String CONNECTIVITY_SERVICE = "connectivity";
    public static final String CLIPBOARD_SERVICE = "clipboard";

    public native Resources getResources();

    public Context getApplicationContext() {
        return this;
    }

    public SharedPreferences getSharedPreferences(String name, int mode) {
        return SharedPreferences.open(name);
    }

    public void startActivity(Intent intent) {
        // Host-safe no-op fallback until full Activity back-stack dispatch is wired.
    }

    /** Returns the named system service manager, or null for services
     *  this device does not provide. Cast to LocationManager,
     *  ConnectivityManager, or ClipboardManager as appropriate. */
    public Object getSystemService(String name) {
        if (LOCATION_SERVICE.equals(name)) {
            return SystemServices.locationManager();
        }
        if (CONNECTIVITY_SERVICE.equals(name)) {
            return SystemServices.connectivityManager();
        }
        if (CLIPBOARD_SERVICE.equals(name)) {
            return SystemServices.clipboardManager();
        }
        return null;
    }
}
