package java.lang;

import java.io.PrintStream;

/** Clean-room System. `out`/`err` are initialized by the generated
 *  `<clinit>` from the field initializers below (the VM runs class
 *  initialization on first active use). */
public final class System {
    public static final PrintStream out = new PrintStream();
    public static final PrintStream err = new PrintStream(true);

    private System() {
    }

    public static native long currentTimeMillis();

    public static native long nanoTime();

    public static native void arraycopy(Object src, int srcPos, Object dest, int destPos, int length);

    public static String lineSeparator() {
        return "\n";
    }
}
