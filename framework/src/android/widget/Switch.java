package android.widget;

import android.content.Context;
import android.util.AttributeSet;

/** Clean-room Material-style Switch toggle. */
public class Switch extends CheckBox {
    private String textOn = "ON";
    private String textOff = "OFF";

    public Switch(Context context) {
        super(context);
    }

    public Switch(Context context, AttributeSet attrs) {
        super(context, attrs);
    }

    public void setTextOn(String textOn) {
        this.textOn = textOn == null ? "" : textOn;
    }

    public void setTextOff(String textOff) {
        this.textOff = textOff == null ? "" : textOff;
    }

    public String getTextOn() {
        return textOn;
    }

    public String getTextOff() {
        return textOff;
    }
}
