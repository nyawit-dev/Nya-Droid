package android.widget;

import android.content.Context;
import android.util.AttributeSet;
import android.view.View;
import android.view.ViewGroup;

public class FrameLayout extends ViewGroup {
    public FrameLayout(Context context) {
        super(context);
    }

    public FrameLayout(Context context, AttributeSet attrs) {
        super(context, attrs);
    }

    protected void onMeasure(int widthSpec, int heightSpec) {
        int padW = getPaddingLeft() + getPaddingRight();
        int padH = getPaddingTop() + getPaddingBottom();
        int childWSpec = MeasureSpec.getMode(widthSpec) == MeasureSpec.UNSPECIFIED
                ? MeasureSpec.makeMeasureSpec(0, MeasureSpec.UNSPECIFIED)
                : MeasureSpec.makeMeasureSpec(
                        Math.max(0, MeasureSpec.getSize(widthSpec) - padW), MeasureSpec.AT_MOST);
        int childHSpec = MeasureSpec.getMode(heightSpec) == MeasureSpec.UNSPECIFIED
                ? MeasureSpec.makeMeasureSpec(0, MeasureSpec.UNSPECIFIED)
                : MeasureSpec.makeMeasureSpec(
                        Math.max(0, MeasureSpec.getSize(heightSpec) - padH), MeasureSpec.AT_MOST);
        int maxW = 0;
        int maxH = 0;
        for (int i = 0; i < getChildCount(); i++) {
            View child = getChildAt(i);
            if (child.getVisibility() == GONE) {
                continue;
            }
            measureChild(child, childWSpec, childHSpec);
            maxW = Math.max(maxW, child.getMeasuredWidth());
            maxH = Math.max(maxH, child.getMeasuredHeight());
        }
        setMeasuredDimension(resolveSize(maxW + padW, widthSpec), resolveSize(maxH + padH, heightSpec));
    }

    protected void onLayout(boolean changed, int left, int top, int right, int bottom) {
        for (int i = 0; i < getChildCount(); i++) {
            View child = getChildAt(i);
            if (child.getVisibility() == GONE) {
                continue;
            }
            int x = getPaddingLeft();
            int y = getPaddingTop();
            child.layout(x, y, x + child.getMeasuredWidth(), y + child.getMeasuredHeight());
        }
    }
}
