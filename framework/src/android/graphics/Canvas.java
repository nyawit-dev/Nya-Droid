package android.graphics;

/** Canvas with a Java-side translation stack; drawing primitives are
 *  native and land in the VM's current framebuffer. */
public final class Canvas {
    private float tx;
    private float ty;
    private float[] stack = new float[32];
    private int depth;

    public Canvas() {
    }

    public void translate(float dx, float dy) {
        tx += dx;
        ty += dy;
    }

    public void save() {
        if (depth + 1 < stack.length) {
            stack[depth++] = tx;
            stack[depth++] = ty;
        }
    }

    public void restore() {
        if (depth >= 2) {
            ty = stack[--depth];
            tx = stack[--depth];
        }
    }

    public void drawRect(float left, float top, float right, float bottom, int color) {
        nativeDrawRect(left + tx, top + ty, right + tx, bottom + ty, color);
    }

    public void drawRoundRect(float left, float top, float right, float bottom, float radius, int color) {
        nativeDrawRoundRect(left + tx, top + ty, right + tx, bottom + ty, radius, color);
    }

    public void drawText(String text, float x, float y, Paint paint) {
        nativeDrawText(text, x + tx, y + ty, paint);
    }

    public void drawBitmap(Bitmap bitmap, float x, float y, Paint paint) {
        if (bitmap != null) {
            nativeDrawBitmap(bitmap, x + tx, y + ty);
        }
    }

    public void drawBitmap(Bitmap bitmap, float x, float y, float width, float height, Paint paint) {
        if (bitmap != null) {
            nativeDrawBitmapScaled(bitmap, x + tx, y + ty, width, height);
        }
    }

    private native void nativeDrawRect(float left, float top, float right, float bottom, int color);

    private native void nativeDrawRoundRect(
            float left, float top, float right, float bottom, float radius, int color);

    private native void nativeDrawText(String text, float x, float y, Paint paint);

    private native void nativeDrawBitmap(Bitmap bitmap, float x, float y);

    private native void nativeDrawBitmapScaled(Bitmap bitmap, float x, float y, float width, float height);
}
