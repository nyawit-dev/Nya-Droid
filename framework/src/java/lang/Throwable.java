package java.lang;

public class Throwable {
    private String detailMessage;
    private Throwable cause;

    public Throwable() {
    }

    public Throwable(String message) {
        this.detailMessage = message;
    }

    public Throwable(String message, Throwable cause) {
        this.detailMessage = message;
        this.cause = cause;
    }

    public String getMessage() {
        return detailMessage;
    }

    public Throwable getCause() {
        return cause;
    }

    public Throwable initCause(Throwable cause) {
        if (cause == this) {
            throw new IllegalArgumentException();
        }
        this.cause = cause;
        return this;
    }

    public String toString() {
        return nativeToString();
    }

    private native String nativeToString();
}
