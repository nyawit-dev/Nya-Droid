package android.view;

import android.content.Context;
import android.graphics.Canvas;
import android.util.AttributeSet;

/** Core view (Fase 3 scope): measure/layout/draw cycle, click and
 *  basic touch dispatch. Coordinates are relative to the parent. */
public class View {
    public static final int VISIBLE = 0;
    public static final int INVISIBLE = 4;
    public static final int GONE = 8;

    public interface OnClickListener {
        void onClick(View v);
    }

    public interface OnTouchListener {
        boolean onTouch(View v, MotionEvent event);
    }

    public interface OnKeyListener {
        boolean onKey(View v, int keyCode, KeyEvent event);
    }

    public static class MeasureSpec {
        public static final int UNSPECIFIED = 0;
        public static final int EXACTLY = 1;
        public static final int AT_MOST = 2;

        public static int makeMeasureSpec(int size, int mode) {
            return (mode << 30) | (size & 0x3FFFFFFF);
        }

        public static int getMode(int spec) {
            return (spec >> 30) & 3;
        }

        public static int getSize(int spec) {
            return spec & 0x3FFFFFFF;
        }
    }

    public static class LayoutParams {
        public static final int MATCH_PARENT = -1;
        public static final int WRAP_CONTENT = -2;

        public int width;
        public int height;

        public LayoutParams(int width, int height) {
            this.width = width;
            this.height = height;
        }
    }

    private final Context context;
    protected int paddingLeft;
    protected int paddingTop;
    protected int paddingRight;
    protected int paddingBottom;
    private int measuredWidth;
    private int measuredHeight;
    private int left;
    private int top;
    private int right;
    private int bottom;
    private int visibility = VISIBLE;
    private ViewGroup parent;
    private int backgroundColor;
    private boolean clickable;
    private boolean pressed;
    private OnClickListener onClickListener;
    private OnTouchListener onTouchListener;
    private OnKeyListener onKeyListener;

    public View(Context context) {
        this.context = context;
    }

    public View(Context context, AttributeSet attrs) {
        this.context = context;
    }

    public Context getContext() {
        return context;
    }

    public void setPadding(int left, int top, int right, int bottom) {
        this.paddingLeft = left;
        this.paddingTop = top;
        this.paddingRight = right;
        this.paddingBottom = bottom;
    }

    public int getPaddingLeft() {
        return paddingLeft;
    }

    public int getPaddingTop() {
        return paddingTop;
    }

    public int getPaddingRight() {
        return paddingRight;
    }

    public int getPaddingBottom() {
        return paddingBottom;
    }

    public void setBackgroundColor(int color) {
        this.backgroundColor = color;
    }

    public int getBackgroundColor() {
        return backgroundColor;
    }

    public void setVisibility(int visibility) {
        this.visibility = visibility;
    }

    public int getVisibility() {
        return visibility;
    }

    protected static int resolveSize(int desired, int spec) {
        int mode = MeasureSpec.getMode(spec);
        int size = MeasureSpec.getSize(spec);
        if (mode == MeasureSpec.EXACTLY) {
            return size;
        }
        if (mode == MeasureSpec.AT_MOST) {
            return Math.min(desired, size);
        }
        return desired;
    }

    protected final void setMeasuredDimension(int measuredWidth, int measuredHeight) {
        this.measuredWidth = measuredWidth;
        this.measuredHeight = measuredHeight;
    }

    public final void measure(int widthSpec, int heightSpec) {
        onMeasure(widthSpec, heightSpec);
    }

    protected void onMeasure(int widthSpec, int heightSpec) {
        setMeasuredDimension(MeasureSpec.getSize(widthSpec), MeasureSpec.getSize(heightSpec));
    }

    public int getMeasuredWidth() {
        return measuredWidth;
    }

    public int getMeasuredHeight() {
        return measuredHeight;
    }

    public final void layout(int l, int t, int r, int b) {
        boolean changed = l != left || t != top || r != right || b != bottom;
        left = l;
        top = t;
        right = r;
        bottom = b;
        onLayout(changed, l, t, r, b);
    }

    protected void onLayout(boolean changed, int left, int top, int right, int bottom) {
    }

    public int getLeft() {
        return left;
    }

    public int getTop() {
        return top;
    }

    public int getRight() {
        return right;
    }

    public int getBottom() {
        return bottom;
    }

    public int getWidth() {
        return right - left;
    }

    public int getHeight() {
        return bottom - top;
    }

    void setParentInternal(ViewGroup parent) {
        this.parent = parent;
    }

    public ViewGroup getParent() {
        return parent;
    }

    public void draw(Canvas canvas) {
        if (visibility != VISIBLE) {
            return;
        }
        if (backgroundColor != 0) {
            canvas.drawRect(0, 0, getWidth(), getHeight(), backgroundColor);
        }
        onDraw(canvas);
    }

    protected void onDraw(Canvas canvas) {
    }

    public boolean dispatchTouchEvent(MotionEvent event) {
        if (onTouchListener != null && onTouchListener.onTouch(this, event)) {
            return true;
        }
        return onTouchEvent(event);
    }

    /** Default touch handling: a clickable view consumes the whole
     *  stream, tracks pressed state, and fires performClick() on an
     *  ACTION_UP that lands inside its bounds. ACTION_CANCEL clears
     *  the press without clicking. */
    public boolean onTouchEvent(MotionEvent event) {
        if (!clickable && onClickListener == null) {
            return false;
        }
        switch (event.getActionMasked()) {
            case MotionEvent.ACTION_DOWN:
                pressed = true;
                return true;
            case MotionEvent.ACTION_MOVE:
                pressed = event.getX() >= 0 && event.getY() >= 0
                        && event.getX() < getWidth() && event.getY() < getHeight();
                return true;
            case MotionEvent.ACTION_UP:
                boolean wasPressed = pressed;
                pressed = false;
                if (wasPressed) {
                    performClick();
                }
                return true;
            case MotionEvent.ACTION_CANCEL:
                pressed = false;
                return true;
            default:
                return false;
        }
    }

    public boolean isPressed() {
        return pressed;
    }

    public void setPressed(boolean pressed) {
        this.pressed = pressed;
    }

    public void setOnTouchListener(OnTouchListener listener) {
        this.onTouchListener = listener;
    }

    public boolean dispatchKeyEvent(KeyEvent event) {
        if (onKeyListener != null
                && onKeyListener.onKey(this, event.getKeyCode(), event)) {
            return true;
        }
        if (event.getAction() == KeyEvent.ACTION_DOWN) {
            return onKeyDown(event.getKeyCode(), event);
        }
        return onKeyUp(event.getKeyCode(), event);
    }

    public boolean onKeyDown(int keyCode, KeyEvent event) {
        return false;
    }

    public boolean onKeyUp(int keyCode, KeyEvent event) {
        return false;
    }

    public void setOnKeyListener(OnKeyListener listener) {
        this.onKeyListener = listener;
    }

    public boolean performClick() {
        if (onClickListener != null) {
            onClickListener.onClick(this);
            return true;
        }
        return false;
    }

    public void setOnClickListener(OnClickListener listener) {
        this.onClickListener = listener;
    }

    public void setClickable(boolean clickable) {
        this.clickable = clickable;
    }

    public boolean isClickable() {
        return clickable;
    }

    public void invalidate() {
        nativeInvalidate();
    }

    private native void nativeInvalidate();
}
