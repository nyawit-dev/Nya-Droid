package java.io;

/** File output via VM host natives (fd table in the VM). */
public class FileOutputStream extends OutputStream {
    private final int fd;

    public FileOutputStream(String path) throws IOException {
        this.fd = openNative(path);
    }

    public FileOutputStream(File file) throws IOException {
        this(file.getPath());
    }

    private static native int openNative(String path) throws IOException;

    public void write(int b) {
        writeNative(new byte[] {(byte) b});
    }

    public void write(byte[] b) {
        writeNative(b);
    }

    public void write(byte[] b, int off, int len) {
        byte[] tmp = new byte[len];
        System.arraycopy(b, off, tmp, 0, len);
        writeNative(tmp);
    }

    private native void writeNative(byte[] b);

    public void close() {
        closeNative();
    }

    private native void closeNative();
}
