package android.location;

import android.os.SystemServices;
import java.util.ArrayList;

/** Reads the device shell's simulated GPS fix. The shell pushes a new
 *  fix whenever its GPS preset changes; registered listeners are
 *  notified synchronously with the new Location. */
public class LocationManager {
    public static final String GPS_PROVIDER = "gps";
    public static final String NETWORK_PROVIDER = "network";
    public static final String PASSIVE_PROVIDER = "passive";

    private final ArrayList<LocationListener> listeners = new ArrayList<LocationListener>();

    public Location getLastKnownLocation(String provider) {
        if (!SystemServices.hasLocation()) {
            return null;
        }
        return SystemServices.currentLocation();
    }

    public boolean isProviderEnabled(String provider) {
        return true;
    }

    public void requestLocationUpdates(String provider, long minTimeMs,
                                       float minDistanceM, LocationListener listener) {
        if (listener != null && !listeners.contains(listener)) {
            listeners.add(listener);
        }
    }

    public void removeUpdates(LocationListener listener) {
        listeners.remove(listener);
    }

    /** Called by the SystemServices bridge when the shell pushes a fix. */
    public void notifyLocationChanged(Location location) {
        for (int i = 0; i < listeners.size(); i++) {
            listeners.get(i).onLocationChanged(location);
        }
    }
}
