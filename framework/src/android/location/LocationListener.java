package android.location;

/** Receives location fixes pushed by the device shell (GPS preset
 *  changes) while registered with LocationManager. */
public interface LocationListener {
    void onLocationChanged(Location location);
}
