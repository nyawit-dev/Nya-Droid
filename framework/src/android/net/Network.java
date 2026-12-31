package android.net;

/** Handle for the device's current network (single simulated network). */
public class Network {
    private final int netId;

    public Network(int netId) {
        this.netId = netId;
    }

    public int getNetId() {
        return netId;
    }
}
