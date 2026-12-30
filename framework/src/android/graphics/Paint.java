package android.graphics;

public class Paint {
    private int color = 0xFF000000;
    private float textSize = 14.0f;

    public Paint() {
    }

    public void setColor(int color) {
        this.color = color;
    }

    public int getColor() {
        return color;
    }

    public void setTextSize(float textSize) {
        this.textSize = textSize;
    }

    public float getTextSize() {
        return textSize;
    }
}
