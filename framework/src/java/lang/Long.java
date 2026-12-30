package java.lang;

public final class Long {
    private final long value;

    private Long(long value) {
        this.value = value;
    }

    public static Long valueOf(long l) {
        return new Long(l);
    }

    public long longValue() {
        return value;
    }

    public static native String toString(long l);

    public static native long parseLong(String s) throws NumberFormatException;

    public String toString() {
        return Long.toString(value);
    }

    public boolean equals(Object o) {
        return o instanceof Long && ((Long) o).value == this.value;
    }

    public int hashCode() {
        return (int) (value ^ (value >>> 32));
    }
}
