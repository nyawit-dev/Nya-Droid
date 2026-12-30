package java.lang;

public final class Integer {
    private final int value;

    private Integer(int value) {
        this.value = value;
    }

    public static Integer valueOf(int i) {
        return new Integer(i);
    }

    public int intValue() {
        return value;
    }

    public static native String toString(int i);

    public static native int parseInt(String s) throws NumberFormatException;

    public String toString() {
        return Integer.toString(value);
    }

    public boolean equals(Object o) {
        return o instanceof Integer && ((Integer) o).value == this.value;
    }

    public int hashCode() {
        return value;
    }
}
