package java.lang;

/** Minimal clean-room root class. Implemented in Java per ADR-2;
 *  identity methods are native (host-provided). */
public class Object {
    public Object() {
    }

    public native String toString();

    public native int hashCode();

    public native boolean equals(Object obj);

    public final native Class<?> getClass();
}
