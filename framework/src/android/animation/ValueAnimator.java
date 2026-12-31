package android.animation;

import java.util.ArrayList;

/** Clean-room ValueAnimator matching core Android animation semantics:
 *  float/int ranges, interpolators, update listeners, and deterministic
 *  frame stepping for host-driven rendering. */
public class ValueAnimator extends Animator {
    public interface AnimatorUpdateListener {
        void onAnimationUpdate(ValueAnimator animation);
    }

    private float startFloat = 0f;
    private float endFloat = 1f;
    private float currentFloat = 0f;
    private int startInt = 0;
    private int endInt = 1;
    private int currentInt = 0;
    private boolean isIntMode = false;
    private float fraction = 0f;
    private long elapsedMs = 0L;
    private final ArrayList<AnimatorUpdateListener> updateListeners =
            new ArrayList<AnimatorUpdateListener>();

    protected void setFloatValues(float start, float end) {
        this.isIntMode = false;
        this.startFloat = start;
        this.endFloat = end;
        this.currentFloat = start;
    }

    public static ValueAnimator ofFloat(float start, float end) {
        ValueAnimator a = new ValueAnimator();
        a.setFloatValues(start, end);
        return a;
    }

    public static ValueAnimator ofInt(int start, int end) {
        ValueAnimator a = new ValueAnimator();
        a.isIntMode = true;
        a.startInt = start;
        a.endInt = end;
        a.currentInt = start;
        return a;
    }

    public void addUpdateListener(AnimatorUpdateListener listener) {
        if (listener != null) {
            updateListeners.add(listener);
        }
    }

    public float getAnimatedFraction() {
        return fraction;
    }

    public float getAnimatedFloatValue() {
        return currentFloat;
    }

    public int getAnimatedIntValue() {
        return currentInt;
    }

    @Override
    public void start() {
        elapsedMs = 0L;
        fraction = 0f;
        updateValue(0f);
        super.start();
        if (getDuration() == 0L) {
            advanceBy(0L);
        }
    }

    /** Advance this animator deterministically by `deltaMs`. */
    public void advanceBy(long deltaMs) {
        if (!isRunning()) {
            return;
        }
        elapsedMs += deltaMs < 0L ? 0L : deltaMs;
        long dur = getDuration();
        float raw = dur == 0L ? 1f : (float) elapsedMs / (float) dur;
        if (raw > 1f) {
            raw = 1f;
        }
        TimeInterpolator interp = getInterpolator();
        // Default Material-like emphasized decelerate curve when none is provided.
        float eased = (interp != null) ? interp.getInterpolation(raw) : (1f - (1f - raw) * (1f - raw) * (1f - raw));
        fraction = eased;
        updateValue(eased);
        for (int i = 0; i < updateListeners.size(); i++) {
            updateListeners.get(i).onAnimationUpdate(this);
        }
        if (raw >= 1f) {
            setRunning(false);
            notifyEnd();
        }
    }

    private void updateValue(float eased) {
        if (isIntMode) {
            currentInt = startInt + (int) ((endInt - startInt) * eased);
        } else {
            currentFloat = startFloat + (endFloat - startFloat) * eased;
        }
    }
}
