package java.io;

/** Clean-room PrintStream. With no wrapped stream it writes through
 *  the VM's native stdout/stderr (`errStream` selects stderr). */
public class PrintStream {
    private final OutputStream out;
    private final boolean errStream;

    public PrintStream() {
        this.out = null;
        this.errStream = false;
    }

    public PrintStream(OutputStream out) {
        this.out = out;
        this.errStream = false;
    }

    public PrintStream(boolean errStream) {
        this.out = null;
        this.errStream = errStream;
    }

    private native void nativeWrite(byte[] b, boolean err);

    private void writeBytes(byte[] b) {
        if (out != null) {
            try {
                out.write(b);
            } catch (IOException ignored) {
            }
        } else {
            nativeWrite(b, errStream);
        }
    }

    public void write(int b) {
        if (out != null) {
            try {
                out.write(b);
            } catch (IOException ignored) {
            }
        } else {
            nativeWrite(new byte[] {(byte) b}, errStream);
        }
    }

    public void write(byte[] b) {
        writeBytes(b);
    }

    public void print(String s) {
        writeBytes((s == null ? "null" : s).getBytes());
    }

    public void println() {
        writeBytes("\n".getBytes());
    }

    public void println(String x) {
        print(x);
        println();
    }

    public void println(int x) {
        println(Integer.toString(x));
    }

    public void println(long x) {
        println(Long.toString(x));
    }

    public void println(boolean x) {
        println(x ? "true" : "false");
    }

    public void println(char x) {
        println(String.valueOf(x));
    }

    public void println(double x) {
        println(String.valueOf(x));
    }

    public void println(float x) {
        println(String.valueOf(x));
    }

    public void println(Object x) {
        println(String.valueOf(x));
    }

    public void flush() {
        if (out != null) {
            try {
                out.flush();
            } catch (IOException ignored) {
            }
        }
    }

    public void close() {
        if (out != null) {
            try {
                out.close();
            } catch (IOException ignored) {
            }
        }
    }
}
