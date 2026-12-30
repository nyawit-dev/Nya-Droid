package java.lang;

/** Clean-room Thread on top of the VM's cooperative scheduler:
 *  `start` registers the target's stack, `yield`/`sleep`/`join`
 *  switch stacks. Subclasses may override `run()` instead. */
public class Thread implements Runnable {
    private final Runnable target;

    public Thread() {
        this.target = null;
    }

    public Thread(Runnable target) {
        this.target = target;
    }

    public void start() {
        startNative(this);
    }

    private static native void startNative(Thread t);

    public void join() throws InterruptedException {
        joinNative(this);
    }

    private static native void joinNative(Thread t);

    public static native void sleep(long millis) throws InterruptedException;

    public static native void yield();

    public static native Thread currentThread();

    public void run() {
        if (target != null) {
            target.run();
        }
    }
}
