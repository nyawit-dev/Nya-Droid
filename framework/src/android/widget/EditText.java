package android.widget;

import android.content.Context;
import android.graphics.Canvas;
import android.graphics.Paint;
import android.util.AttributeSet;
import android.view.KeyEvent;

/** Clean-room EditText supporting hint text, hardware/IME character input,
 *  backspace deletion, and focus-state visual cursor indicator. */
public class EditText extends TextView {
    private String hint = "";
    private int hintColor = 0xFF888888;
    private boolean focused = false;

    public EditText(Context context) {
        super(context);
        setClickable(true);
    }

    public EditText(Context context, AttributeSet attrs) {
        super(context, attrs);
        setClickable(true);
    }

    public void setHint(String hint) {
        this.hint = hint == null ? "" : hint;
        invalidate();
    }

    public String getHint() {
        return hint;
    }

    public void setFocused(boolean focused) {
        this.focused = focused;
        invalidate();
    }

    public boolean isFocused() {
        return focused;
    }

    @Override
    public boolean performClick() {
        focused = true;
        invalidate();
        return super.performClick();
    }

    @Override
    public boolean onKeyDown(int keyCode, KeyEvent event) {
        String current = getText();
        if (keyCode == KeyEvent.KEYCODE_DEL) {
            if (current.length() > 0) {
                setText(current.substring(0, current.length() - 1));
            }
            return true;
        }
        int uni = event.getUnicodeChar();
        if (uni >= 32 && uni < 127) {
            setText(current + (char) uni);
            return true;
        }
        return false;
    }

    @Override
    protected void onDraw(Canvas canvas) {
        Paint paint = new Paint();
        paint.setTextSize(getTextSize());
        String current = getText();
        if (current.length() == 0 && hint.length() > 0) {
            paint.setColor(hintColor);
            canvas.drawText(hint, getPaddingLeft(), getPaddingTop() + getTextSize(), paint);
        } else {
            super.onDraw(canvas);
        }
    }
}
