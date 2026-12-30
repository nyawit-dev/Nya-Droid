package java.lang;

/** Clean-room String backed by a UTF-8 byte array held in a Java field.
 *  Encoding/decoding primitives are native (host-provided). */
public final class String implements CharSequence {
    private final byte[] value;

    public String() {
        this.value = new byte[0];
    }

    public String(String original) {
        if (original == null) {
            throw new NullPointerException();
        }
        this.value = original.value;
    }

    // Constructors cannot be native in Java; they delegate to the
    // private native decode/encode helpers below (which return the
    // normalized UTF-8 bytes for the `value` field).
    public String(byte[] bytes) {
        this.value = nativeDecodeBytes(bytes, 0, bytes.length);
    }

    public String(byte[] bytes, int offset, int length) {
        this.value = nativeDecodeBytes(bytes, offset, length);
    }

    public String(byte[] bytes, int offset, int length, String charsetName)
            throws java.io.UnsupportedEncodingException {
        this.value = nativeDecodeBytes(bytes, offset, length);
    }

    public String(char[] value) {
        this.value = nativeEncodeChars(value);
    }

    private static native byte[] nativeDecodeBytes(byte[] bytes, int offset, int length);

    private static native byte[] nativeEncodeChars(char[] value);

    public native byte[] getBytes();

    public native byte[] getBytes(String charsetName) throws java.io.UnsupportedEncodingException;

    public native int length();

    public boolean isEmpty() {
        return length() == 0;
    }

    public native char charAt(int index);

    public native boolean equals(Object anObject);

    public String toString() {
        return this;
    }

    public native String substring(int beginIndex);

    public native String substring(int beginIndex, int endIndex);

    public native CharSequence subSequence(int start, int end);

    public native int indexOf(String str);

    public static String valueOf(Object obj) {
        return obj == null ? "null" : obj.toString();
    }

    public static String valueOf(int i) {
        return Integer.toString(i);
    }

    public static String valueOf(long l) {
        return Long.toString(l);
    }

    public static String valueOf(boolean b) {
        return b ? "true" : "false";
    }

    public static String valueOf(char c) {
        return new String(new char[] {c});
    }

    public native static String valueOf(double d);

    public native static String valueOf(float f);
}
