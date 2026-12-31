package android.animation;

import java.util.ArrayList;

/** Clean-room base class for Android property/value animators. */
public abstract class Animator {
    public interface AnimatorListener {
        void onAnimationStart(Animator animation);
        void onAnimationEnd(Animator animation);
        void onAnimationCancel(Animator animation);
    }

    private long duration = 300L;
    private TimeInterpolator interpolator;
    private boolean running = false;
    private final ArrayList<AnimatorListener> listeners = new ArrayList<AnimatorListener>();

    public long getDuration() {
        return duration;
    }

    public Animator setDuration(long duration) {
        this.duration = duration < 0L ? 0L : duration;
        return this;
    }

    public TimeInterpolator getInterpolator() {
        return interpolator;
    }

    public void setInterpolator(TimeInterpolator value) {
        this.interpolator = value;
    }

    public void addListener(AnimatorListener listener) {
        if (listener != null) {
            listeners.add(listener);
        }
    }

    public boolean isRunning() {
        return running;
    }

    protected void setRunning(boolean value) {
        this.running = value;
    }

    protected void notifyStart() {
        for (int i = 0; i < listeners.size(); i++) {
            listeners.get(i).onAnimationStart(this);
        }
    }

    protected void notifyEnd() {
        for (int i = 0; i < listeners.size(); i++) {
            listeners.get(i).onAnimationEnd(this);
        }
    }

    protected void notifyCancel() {
        for (int i = 0; i < listeners.size(); i++) {
            listeners.get(i).onAnimationCancel(this);
        }
    }

    public void start() {
        running = true;
        notifyStart();
    }

    public void cancel() {
        if (running) {
            running = false;
            notifyCancel();
        }
    }
}
