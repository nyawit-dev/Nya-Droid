package android.widget;

import android.content.Context;
import android.graphics.Canvas;
import android.graphics.Paint;
import android.util.AttributeSet;
import android.view.View;

public class TextView extends View {
    private String text = "";
    private int textColor = 0xFF000000;
    private float textSize = 14.0f;

    public TextView(Context context) {
        super(context);
    }

    public TextView(Context context, AttributeSet attrs) {
        super(context, attrs);
    }

    public void setText(String text) {
        this.text = text == null ? "" : text;
        invalidate();
    }

    public void setText(CharSequence text) {
        this.text = text == null ? "" : text.toString();
        invalidate();
    }

    public String getText() {
        return text;
    }

    public void setTextColor(int color) {
        this.textColor = color;
    }

    public void setTextSize(float size) {
        this.textSize = size;
    }

    public float getTextSize() {
        return textSize;
    }

    protected void onMeasure(int widthSpec, int heightSpec) {
        int desiredW = (int) (text.length() * textSize * 0.6f)
                + getPaddingLeft() + getPaddingRight();
        int desiredH = (int) (textSize * 1.4f) + getPaddingTop() + getPaddingBottom();
        setMeasuredDimension(resolveSize(desiredW, widthSpec), resolveSize(desiredH, heightSpec));
    }

    protected void onDraw(Canvas canvas) {
        Paint paint = new Paint();
        paint.setColor(textColor);
        paint.setTextSize(textSize);
        canvas.drawText(text, getPaddingLeft(), getPaddingTop() + textSize, paint);
    }
}
