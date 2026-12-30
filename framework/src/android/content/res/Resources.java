package android.content.res;

import android.graphics.drawable.Drawable;

public class Resources {
    public static class NotFoundException extends RuntimeException {
        public NotFoundException() {
            super();
        }

        public NotFoundException(String message) {
            super(message);
        }
    }

    public native String getString(int id) throws NotFoundException;

    public native Drawable getDrawable(int id) throws NotFoundException;

    public native int getIdentifier(String name, String defType, String defPackage);
}
