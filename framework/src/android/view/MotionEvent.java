package android.view;

/** Touch event delivered to the app as an ordered stream:
 *  ACTION_DOWN, zero or more ACTION_MOVE, then ACTION_UP or
 *  ACTION_CANCEL. Times are uptime milliseconds; getDownTime() is the
 *  time of the stream's ACTION_DOWN and is shared by every event in
 *  the stream. ACTION_SCROLL is a standalone wheel/trackpad event
 *  carrying AXIS_VSCROLL. */
public final class MotionEvent {
    public static final int ACTION_DOWN = 0;
    public static final int ACTION_UP = 1;
    public static final int ACTION_MOVE = 2;
    public static final int ACTION_CANCEL = 3;
    public static final int ACTION_SCROLL = 8;

    public static final int AXIS_VSCROLL = 9;
    public static final int AXIS_HSCROLL = 10;

    private final long downTime;
    private final long eventTime;
    private final int action;
    private final float x;
    private final float y;
    private final int metaState;
    private final float vscroll;

    private MotionEvent(long downTime, long eventTime, int action,
                        float x, float y, int metaState, float vscroll) {
        this.downTime = downTime;
        this.eventTime = eventTime;
        this.action = action;
        this.x = x;
        this.y = y;
        this.metaState = metaState;
        this.vscroll = vscroll;
    }

    public static MotionEvent obtain(long downTime, long eventTime, int action,
                                     float x, float y, int metaState) {
        return new MotionEvent(downTime, eventTime, action, x, y, metaState, 0f);
    }

    /** Legacy factory kept for older callers; times default to 0. */
    public static MotionEvent obtain(int action, float x, float y) {
        return new MotionEvent(0, 0, action, x, y, 0, 0f);
    }

    public static MotionEvent obtainScroll(long eventTime, float x, float y, float vscroll) {
        return new MotionEvent(eventTime, eventTime, ACTION_SCROLL, x, y, 0, vscroll);
    }

    /** Copy with coordinates offset (used by ViewGroup dispatch so a
     *  child sees positions relative to itself while times and the
     *  stream identity are preserved). */
    public MotionEvent offsetBy(float dx, float dy) {
        return new MotionEvent(downTime, eventTime, action, x + dx, y + dy, metaState, vscroll);
    }

    public int getAction() {
        return action;
    }

    public int getActionMasked() {
        return action;
    }

    public float getX() {
        return x;
    }

    public float getY() {
        return y;
    }

    public float getRawX() {
        return x;
    }

    public float getRawY() {
        return y;
    }

    public long getDownTime() {
        return downTime;
    }

    public long getEventTime() {
        return eventTime;
    }

    public int getMetaState() {
        return metaState;
    }

    public int getPointerCount() {
        return 1;
    }

    public int getPointerId(int pointerIndex) {
        return 0;
    }

    public float getAxisValue(int axis) {
        if (axis == AXIS_VSCROLL) {
            return vscroll;
        }
        return 0f;
    }

    public void recycle() {
    }
}
