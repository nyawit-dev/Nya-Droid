package android.widget;

import android.content.Context;
import android.graphics.Canvas;
import android.util.AttributeSet;
import android.view.View;

/** Clean-room ProgressBar supporting determinate and indeterminate modes. */
public class ProgressBar extends View {
    private int max = 100;
    private int progress = 0;
    private boolean indeterminate = false;
    private int trackColor = 0xFFE2E8F0;
    private int barColor = 0xFF6366F1;

    public ProgressBar(Context context) {
        super(context);
    }

    public ProgressBar(Context context, AttributeSet attrs) {
        super(context, attrs);
    }

    public int getMax() {
        return max;
    }

    public void setMax(int max) {
        this.max = max < 1 ? 1 : max;
        if (progress > this.max) {
            progress = this.max;
        }
        invalidate();
    }

    public int getProgress() {
        return progress;
    }

    public void setProgress(int progress) {
        if (progress < 0) {
            progress = 0;
        } else if (progress > max) {
            progress = max;
        }
        this.progress = progress;
        invalidate();
    }

    public boolean isIndeterminate() {
        return indeterminate;
    }

    public void setIndeterminate(boolean indeterminate) {
        this.indeterminate = indeterminate;
        invalidate();
    }

    @Override
    protected void onDraw(Canvas canvas) {
        int w = getWidth();
        int h = getHeight();
        canvas.drawRect(0, 0, w, h, trackColor);
        int fillW = indeterminate ? (w / 3) : (int) ((long) w * progress / max);
        if (fillW > 0) {
            canvas.drawRect(0, 0, fillW, h, barColor);
        }
    }
}
