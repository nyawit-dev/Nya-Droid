package android.widget;

import android.content.Context;
import android.graphics.Canvas;
import android.graphics.drawable.Drawable;
import android.util.AttributeSet;
import android.view.View;

public class ImageView extends View {
    private Drawable drawable;

    public ImageView(Context context) {
        super(context);
    }

    public ImageView(Context context, AttributeSet attrs) {
        super(context, attrs);
    }

    public void setImageDrawable(Drawable drawable) {
        this.drawable = drawable;
        invalidate();
    }

    public void setImageResource(int resId) {
        setImageDrawable(getContext().getResources().getDrawable(resId));
    }

    public Drawable getDrawable() {
        return drawable;
    }

    protected void onMeasure(int widthSpec, int heightSpec) {
        int intrinsicW = drawable != null ? drawable.getIntrinsicWidth() : 0;
        int intrinsicH = drawable != null ? drawable.getIntrinsicHeight() : 0;
        setMeasuredDimension(
                resolveSize(intrinsicW + getPaddingLeft() + getPaddingRight(), widthSpec),
                resolveSize(intrinsicH + getPaddingTop() + getPaddingBottom(), heightSpec));
    }

    protected void onDraw(Canvas canvas) {
        if (drawable != null && drawable.getBitmap() != null) {
            canvas.drawBitmap(drawable.getBitmap(), 0, 0, getWidth(), getHeight(), null);
        }
    }
}
