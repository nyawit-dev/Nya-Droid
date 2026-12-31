package android.widget;

import android.content.Context;
import android.graphics.Canvas;
import android.util.AttributeSet;
import android.view.View;

/** Clean-room vertical ScrollView container clamping scroll offset to content height. */
public class ScrollView extends FrameLayout {
    private int scrollY = 0;

    public ScrollView(Context context) {
        super(context);
    }

    public ScrollView(Context context, AttributeSet attrs) {
        super(context, attrs);
    }

    public int getScrollY() {
        return scrollY;
    }

    public void scrollTo(int x, int y) {
        int maxScroll = computeMaxScrollY();
        if (y < 0) {
            y = 0;
        } else if (y > maxScroll) {
            y = maxScroll;
        }
        scrollY = y;
        invalidate();
    }

    public void scrollBy(int dx, int dy) {
        scrollTo(0, scrollY + dy);
    }

    private int computeMaxScrollY() {
        int contentH = 0;
        for (int i = 0; i < getChildCount(); i++) {
            View child = getChildAt(i);
            if (child.getVisibility() != GONE) {
                contentH = Math.max(contentH, child.getMeasuredHeight());
            }
        }
        int visibleH = Math.max(0, getHeight() - getPaddingTop() - getPaddingBottom());
        return Math.max(0, contentH - visibleH);
    }

    @Override
    public void draw(Canvas canvas) {
        super.draw(canvas);
    }
}
