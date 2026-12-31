package android.widget;

import android.content.Context;
import android.util.AttributeSet;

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

    // Touch stream handling (pressed state, click on ACTION_UP inside
    // bounds, cancel) is inherited from View.onTouchEvent.
}
