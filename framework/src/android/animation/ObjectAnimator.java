package android.animation;

/** Clean-room ObjectAnimator layered on top of ValueAnimator. */
public class ObjectAnimator extends ValueAnimator {
    private final Object target;
    private final String propertyName;

    private ObjectAnimator(Object target, String propertyName) {
        this.target = target;
        this.propertyName = propertyName;
    }

    public static ObjectAnimator ofFloat(Object target, String propertyName, float start, float end) {
        ObjectAnimator anim = new ObjectAnimator(target, propertyName);
        anim.setFloatValues(start, end);
        return anim;
    }

    public Object getTarget() {
        return target;
    }

    public String getPropertyName() {
        return propertyName;
    }

    public float getPropertyFloatValue() {
        return getAnimatedFloatValue();
    }
}
