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

    public boolean dispatchTouchEvent(MotionEvent event) {
        float x = event.getX();
        float y = event.getY();
        for (int i = children.size() - 1; i >= 0; i--) {
            View child = children.get(i);
            if (child.getVisibility() != VISIBLE) {
                continue;
            }
            int cx = (int) x - child.getLeft();
            int cy = (int) y - child.getTop();
            if (cx >= 0 && cy >= 0 && cx < child.getWidth() && cy < child.getHeight()) {
                if (child.dispatchTouchEvent(MotionEvent.obtain(event.getActionMasked(), cx, cy))) {
                    return true;
                }
            }
        }
        return super.dispatchTouchEvent(event);
    }
}
