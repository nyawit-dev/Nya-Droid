package java.lang;

/** Minimal reflection entry point. Class objects are allocated by the
 *  VM (`const-class`, `Object.getClass`, `Class.forName`) with the
 *  binary name stored in the `name` field. */
public final class Class<T> {
    private final String name;

    private Class(String name) {
        this.name = name;
    }

    public String getName() {
        return name;
    }

    public native String getSimpleName();

    public static native Class<?> forName(String className) throws ClassNotFoundException;

    public native boolean isInstance(Object obj);

    public String toString() {
        return "class " + name;
    }
}
