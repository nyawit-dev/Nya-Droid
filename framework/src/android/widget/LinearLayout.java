package android.widget;

import android.content.Context;
import android.util.AttributeSet;
import android.view.View;
import android.view.ViewGroup;

public class LinearLayout extends ViewGroup {
    public static final int HORIZONTAL = 0;
    public static final int VERTICAL = 1;

    private int orientation = VERTICAL;

    public LinearLayout(Context context) {
        super(context);
    }

    public LinearLayout(Context context, AttributeSet attrs) {
        super(context, attrs);
    }

    public void setOrientation(int orientation) {
        this.orientation = orientation;
    }

    public int getOrientation() {
        return orientation;
    }

    protected void onMeasure(int widthSpec, int heightSpec) {
        int padW = getPaddingLeft() + getPaddingRight();
        int padH = getPaddingTop() + getPaddingBottom();
        int availW = Math.max(0, MeasureSpec.getSize(widthSpec) - padW);
        int availH = Math.max(0, MeasureSpec.getSize(heightSpec) - padH);
        if (orientation == VERTICAL) {
            int totalH = padH;
            int maxW = 0;
            int childWSpec = MeasureSpec.getMode(widthSpec) == MeasureSpec.UNSPECIFIED
                    ? MeasureSpec.makeMeasureSpec(0, MeasureSpec.UNSPECIFIED)
                    : MeasureSpec.makeMeasureSpec(availW, MeasureSpec.AT_MOST);
            int childHSpec = MeasureSpec.makeMeasureSpec(0, MeasureSpec.UNSPECIFIED);
            for (int i = 0; i < getChildCount(); i++) {
                View child = getChildAt(i);
                if (child.getVisibility() == GONE) {
                    continue;
                }
                measureChild(child, childWSpec, childHSpec);
                totalH += child.getMeasuredHeight();
                maxW = Math.max(maxW, child.getMeasuredWidth());
            }
            setMeasuredDimension(resolveSize(maxW + padW, widthSpec), resolveSize(totalH, heightSpec));
        } else {
            int totalW = padW;
            int maxH = 0;
            int childHSpec = MeasureSpec.getMode(heightSpec) == MeasureSpec.UNSPECIFIED
                    ? MeasureSpec.makeMeasureSpec(0, MeasureSpec.UNSPECIFIED)
                    : MeasureSpec.makeMeasureSpec(availH, MeasureSpec.AT_MOST);
            int childWSpec = MeasureSpec.makeMeasureSpec(0, MeasureSpec.UNSPECIFIED);
            for (int i = 0; i < getChildCount(); i++) {
                View child = getChildAt(i);
                if (child.getVisibility() == GONE) {
                    continue;
                }
                measureChild(child, childWSpec, childHSpec);
                totalW += child.getMeasuredWidth();
                maxH = Math.max(maxH, child.getMeasuredHeight());
            }
            setMeasuredDimension(resolveSize(totalW, widthSpec), resolveSize(maxH + padH, heightSpec));
        }
    }

    protected void onLayout(boolean changed, int left, int top, int right, int bottom) {
        int x = getPaddingLeft();
        int y = getPaddingTop();
        for (int i = 0; i < getChildCount(); i++) {
            View child = getChildAt(i);
            if (child.getVisibility() == GONE) {
                continue;
            }
            if (orientation == VERTICAL) {
                child.layout(x, y, x + child.getMeasuredWidth(), y + child.getMeasuredHeight());
                y += child.getMeasuredHeight();
            } else {
                child.layout(x, y, x + child.getMeasuredWidth(), y + child.getMeasuredHeight());
                x += child.getMeasuredWidth();
            }
        }
    }
}
