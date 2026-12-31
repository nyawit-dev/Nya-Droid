package android.widget;

import android.content.Context;
import android.util.AttributeSet;
import android.view.View;

/** Clean-room CheckBox toggling checked state on click. */
public class CheckBox extends Button {
    public interface OnCheckedChangeListener {
        void onCheckedChanged(View buttonView, boolean isChecked);
    }

    private boolean checked = false;
    private OnCheckedChangeListener listener;

    public CheckBox(Context context) {
        super(context);
    }

    public CheckBox(Context context, AttributeSet attrs) {
        super(context, attrs);
    }

    public boolean isChecked() {
        return checked;
    }

    public void setChecked(boolean checked) {
        if (this.checked != checked) {
            this.checked = checked;
            if (listener != null) {
                listener.onCheckedChanged(this, checked);
            }
            invalidate();
        }
    }

    public void toggle() {
        setChecked(!checked);
    }

    public void setOnCheckedChangeListener(OnCheckedChangeListener listener) {
        this.listener = listener;
    }

    @Override
    public boolean performClick() {
        toggle();
        return super.performClick();
    }
}
