package android.net;

import android.os.SystemServices;
import java.util.ArrayList;

/** Reads the device shell's simulated network mode (Wi-Fi / 5G / LTE /
 *  3G / offline). Registered callbacks fire when connectivity is
 *  gained or lost. */
public class ConnectivityManager {
    public static final int TYPE_MOBILE = 0;
    public static final int TYPE_WIFI = 1;

    public static class NetworkCallback {
        public void onAvailable(Network network) {
        }

        public void onLost(Network network) {
        }
    }

    private final ArrayList<NetworkCallback> callbacks = new ArrayList<NetworkCallback>();
    private final Network network = new Network(100);

    /** Null when the device is offline, like real Android. */
    public NetworkInfo getActiveNetworkInfo() {
        if (!SystemServices.networkConnected()) {
            return null;
        }
        return new NetworkInfo(SystemServices.networkType(), true);
    }

    public NetworkInfo getNetworkInfo(int networkType) {
        boolean connected = SystemServices.networkConnected()
                && SystemServices.networkType() == networkType;
        return new NetworkInfo(networkType, connected);
    }

    public Network getActiveNetwork() {
        return SystemServices.networkConnected() ? network : null;
    }

    public boolean isActiveNetworkMetered() {
        return SystemServices.networkMetered();
    }

    public void registerDefaultNetworkCallback(NetworkCallback callback) {
        if (callback != null && !callbacks.contains(callback)) {
            callbacks.add(callback);
            if (SystemServices.networkConnected()) {
                callback.onAvailable(network);
            }
        }
    }

    public void unregisterNetworkCallback(NetworkCallback callback) {
        callbacks.remove(callback);
    }

    /** Called by the SystemServices bridge on connectivity changes. */
    public void notifyConnectivityChanged(boolean connected) {
        for (int i = 0; i < callbacks.size(); i++) {
            if (connected) {
                callbacks.get(i).onAvailable(network);
            } else {
                callbacks.get(i).onLost(network);
            }
        }
    }
}
