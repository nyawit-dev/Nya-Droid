package android.animation;

/** Maps normalized elapsed animation fraction (0..1) to interpolated fraction. */
public interface TimeInterpolator {
    float getInterpolation(float input);
}
