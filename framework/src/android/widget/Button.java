package android.widget;

import android.content.Context;
import android.util.AttributeSet;
import android.view.MotionEvent;

public class Button extends TextView {
    public Button(Context context) {
        super(context);
        setBackgroundColor(0xFFCCCCCC);
        setClickable(true);
    }

    public Button(Context context, AttributeSet attrs) {
        super(context, attrs);
        setBackgroundColor(0xFFCCCCCC);
        setClickable(true);
    }

    public boolean onTouchEvent(MotionEvent event) {
        if (!isClickable()) {
            return false;
        }
        int action = event.getActionMasked();
        if (action == MotionEvent.ACTION_DOWN) {
            return true;
        }
        if (action == MotionEvent.ACTION_UP) {
            performClick();
            return true;
        }
        return super.onTouchEvent(event);
    }
}
