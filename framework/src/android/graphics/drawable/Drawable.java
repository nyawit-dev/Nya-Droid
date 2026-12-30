package android.graphics.drawable;

import android.graphics.Bitmap;

public class Drawable {
    private final Bitmap bitmap;

    public Drawable(Bitmap bitmap) {
        this.bitmap = bitmap;
    }

    public Bitmap getBitmap() {
        return bitmap;
    }

    public int getIntrinsicWidth() {
        return bitmap == null ? 0 : bitmap.getWidth();
    }

    public int getIntrinsicHeight() {
        return bitmap == null ? 0 : bitmap.getHeight();
    }
}
