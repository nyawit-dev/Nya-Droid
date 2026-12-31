package android.location;

/** A geographic fix as reported by the simulated device. */
public class Location {
    private String provider;
    private double latitude;
    private double longitude;
    private double altitude;
    private float accuracy;
    private long time;

    public Location(String provider) {
        this.provider = provider;
    }

    public String getProvider() {
        return provider;
    }

    public void setProvider(String provider) {
        this.provider = provider;
    }

    public double getLatitude() {
        return latitude;
    }

    public void setLatitude(double latitude) {
        this.latitude = latitude;
    }

    public double getLongitude() {
        return longitude;
    }

    public void setLongitude(double longitude) {
        this.longitude = longitude;
    }

    public double getAltitude() {
        return altitude;
    }

    public void setAltitude(double altitude) {
        this.altitude = altitude;
    }

    public float getAccuracy() {
        return accuracy;
    }

    public void setAccuracy(float accuracy) {
        this.accuracy = accuracy;
    }

    /** Wall-clock time of the fix, milliseconds since the epoch. */
    public long getTime() {
        return time;
    }

    public void setTime(long time) {
        this.time = time;
    }
}
