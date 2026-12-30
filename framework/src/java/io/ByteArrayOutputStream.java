package java.io;

public class ByteArrayOutputStream extends OutputStream {
    private byte[] buf;
    private int count;

    public ByteArrayOutputStream() {
        this.buf = new byte[32];
    }

    private void ensure(int min) {
        if (min > buf.length) {
            byte[] next = new byte[Math.max(min, buf.length * 2)];
            System.arraycopy(buf, 0, next, 0, count);
            buf = next;
        }
    }

    public void write(int b) {
        ensure(count + 1);
        buf[count++] = (byte) b;
    }

    public void write(byte[] b, int off, int len) {
        ensure(count + len);
        System.arraycopy(b, off, buf, count, len);
        count += len;
    }

    public int size() {
        return count;
    }

    public byte[] toByteArray() {
        byte[] out = new byte[count];
        System.arraycopy(buf, 0, out, 0, count);
        return out;
    }

    public String toString() {
        try {
            return new String(buf, 0, count, "UTF-8");
        } catch (UnsupportedEncodingException e) {
            return "";
        }
    }
}
