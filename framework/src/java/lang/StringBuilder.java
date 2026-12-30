package java.lang;

/** Clean-room StringBuilder. Storage is an immutable String replaced
 *  via a native concatenation primitive (sufficient for Fase 2). */
public final class StringBuilder {
    private String value;

    public StringBuilder() {
        this.value = "";
    }

    public StringBuilder(String str) {
        this.value = str == null ? "null" : str;
    }

    public StringBuilder append(String str) {
        value = nativeConcat(value, str == null ? "null" : str);
        return this;
    }

    public StringBuilder append(int i) {
        return append(Integer.toString(i));
    }

    public StringBuilder append(long l) {
        return append(Long.toString(l));
    }

    public StringBuilder append(boolean b) {
        return append(b ? "true" : "false");
    }

    public StringBuilder append(char c) {
        return append(String.valueOf(c));
    }

    public StringBuilder append(Object obj) {
        return append(String.valueOf(obj));
    }

    public StringBuilder append(CharSequence cs) {
        return append(cs == null ? "null" : cs.toString());
    }

    public StringBuilder append(StringBuilder sb) {
        return append(sb == null ? "null" : sb.toString());
    }

    public int length() {
        return value.length();
    }

    public String toString() {
        return value;
    }

    private static native String nativeConcat(String a, String b);
}
