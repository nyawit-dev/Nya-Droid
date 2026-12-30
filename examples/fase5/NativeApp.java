public class NativeApp {
    public static native int add(int a, int b);

    public static void main(String[] args) {
        System.loadLibrary("demo");
        int v = add(20, 22);
        System.out.println("native=" + v);
    }
}
