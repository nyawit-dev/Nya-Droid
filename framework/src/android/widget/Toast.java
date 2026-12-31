package android.widget;

import android.content.Context;

/** Clean-room Android Toast pill API. */
public class Toast {
    public static final int LENGTH_SHORT = 0;
    public static final int LENGTH_LONG = 1;

    private final CharSequence text;
    private final int duration;
    private boolean shown = false;

    private Toast(CharSequence text, int duration) {
        this.text = text;
        this.duration = duration;
    }

    public static Toast makeText(Context context, CharSequence text, int duration) {
        return new Toast(text, duration);
    }

    public void show() {
        shown = true;
        if (text != null) {
            System.out.println("[toast] " + text.toString());
        }
    }

    public void cancel() {
        shown = false;
    }

    public boolean isShown() {
        return shown;
    }

    public int getDuration() {
        return duration;
    }

    public CharSequence getText() {
        return text;
    }
}
