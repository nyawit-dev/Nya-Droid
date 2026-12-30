package java.io;

/** File input via VM host natives (fd table in the VM). */
public class FileInputStream extends InputStream {
    private final int fd;

    public FileInputStream(String path) throws IOException {
        this.fd = openNative(path);
    }

    public FileInputStream(File file) throws IOException {
        this(file.getPath());
    }

    private static native int openNative(String path) throws IOException;

    public int read() {
        return readNative();
    }

    private native int readNative();

    public void close() {
        closeNative();
    }

    private native void closeNative();
}
