package android.view;

import android.content.Context;
import android.graphics.Canvas;
import android.util.AttributeSet;
import java.util.ArrayList;

public class ViewGroup extends View {
    private final ArrayList<View> children = new ArrayList<View>();

    public ViewGroup(Context context) {
        super(context);
    }

    public ViewGroup(Context context, AttributeSet attrs) {
        super(context, attrs);
    }

    public void addView(View child) {
        children.add(child);
        child.setParentInternal(this);
    }

    public void removeView(View child) {
        children.remove(child);
    }

    public int getChildCount() {
        return children.size();
    }

    public View getChildAt(int index) {
        return children.get(index);
    }

    protected void measureChild(View child, int widthSpec, int heightSpec) {
        child.measure(widthSpec, heightSpec);
    }

    protected void onMeasure(int widthSpec, int heightSpec) {
        int desiredW = getPaddingLeft() + getPaddingRight();
        int desiredH = getPaddingTop() + getPaddingBottom();
        int childWSpec = MeasureSpec.makeMeasureSpec(MeasureSpec.getSize(widthSpec), MeasureSpec.AT_MOST);
        int childHSpec = MeasureSpec.makeMeasureSpec(MeasureSpec.getSize(heightSpec), MeasureSpec.AT_MOST);
        for (int i = 0; i < children.size(); i++) {
            View child = children.get(i);
            if (child.getVisibility() == GONE) {
                continue;
            }
            measureChild(child, childWSpec, childHSpec);
            desiredW = Math.max(desiredW, child.getMeasuredWidth() + getPaddingLeft() + getPaddingRight());
            desiredH = Math.max(desiredH, child.getMeasuredHeight() + getPaddingTop() + getPaddingBottom());
        }
        setMeasuredDimension(resolveSize(desiredW, widthSpec), resolveSize(desiredH, heightSpec));
    }

    public void draw(Canvas canvas) {
        super.draw(canvas);
        for (int i = 0; i < children.size(); i++) {
            View child = children.get(i);
            if (child.getVisibility() != VISIBLE) {
                continue;
            }
            canvas.save();
            canvas.translate(child.getLeft(), child.getTop());
            child.draw(canvas);
            canvas.restore();
        }
    }

    /** Child that consumed ACTION_DOWN; it keeps receiving the rest
     *  of the stream (MOVE/UP/CANCEL) even outside its bounds, like
     *  Android's touch target. */
    private View touchTarget;

    public boolean onInterceptTouchEvent(MotionEvent event) {
        return false;
    }

    public boolean dispatchTouchEvent(MotionEvent event) {
        int action = event.getActionMasked();
        if (action == MotionEvent.ACTION_DOWN) {
            touchTarget = null;
            if (!onInterceptTouchEvent(event)) {
                for (int i = children.size() - 1; i >= 0; i--) {
                    View child = children.get(i);
                    if (child.getVisibility() != VISIBLE) {
                        continue;
                    }
                    float cx = event.getX() - child.getLeft();
                    float cy = event.getY() - child.getTop();
                    if (cx >= 0 && cy >= 0
                            && cx < child.getWidth() && cy < child.getHeight()
                            && child.dispatchTouchEvent(event.offsetBy(
                                    -child.getLeft(), -child.getTop()))) {
                        touchTarget = child;
                        return true;
                    }
                }
            }
            return super.dispatchTouchEvent(event);
        }
        if (touchTarget != null) {
            View target = touchTarget;
            if (action == MotionEvent.ACTION_UP
                    || action == MotionEvent.ACTION_CANCEL) {
                touchTarget = null;
            }
            return target.dispatchTouchEvent(
                    event.offsetBy(-target.getLeft(), -target.getTop()));
        }
        return super.dispatchTouchEvent(event);
    }

    /** No focus model yet: offer the key to children topmost-first,
     *  then to this group's own listener/onKeyDown/onKeyUp. */
    public boolean dispatchKeyEvent(KeyEvent event) {
        for (int i = children.size() - 1; i >= 0; i--) {
            View child = children.get(i);
            if (child.getVisibility() == VISIBLE
                    && child.dispatchKeyEvent(event)) {
                return true;
            }
        }
        return super.dispatchKeyEvent(event);
    }
}
