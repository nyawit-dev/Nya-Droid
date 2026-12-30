import java.io.ByteArrayOutputStream;
import java.io.FileInputStream;
import java.io.FileOutputStream;
import java.io.PrintStream;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.Objects;
import java.util.Optional;

/** Fase 2 demo app: runs on the Java framework (framework.dex), not on
 *  host stubs. Expected stdout is asserted in crates/vm/tests/fase2.rs;
 *  the `err-line` at the end goes to stderr by design. */
public class TestApp {
    public static void main(String[] args) throws Exception {
        System.out.println("fase2-start");

        System.out.println(Math.max(3, 7));
        System.out.println(Math.abs(-5));
        System.out.println(Math.min(2, 9));
        System.out.println(Math.pow(2.0, 3.0));

        System.out.println(Integer.parseInt("42") + 1);
        try {
            Integer.parseInt("x");
            System.out.println("no-throw");
        } catch (NumberFormatException e) {
            System.out.println("nfe:" + e.getMessage());
        }

        String s = "hello";
        System.out.println(s.length());
        System.out.println(s.charAt(1));
        System.out.println(s.substring(1, 3));
        System.out.println(s.equals("hello"));
        System.out.println("a" + "b" + 1);

        StringBuilder sb = new StringBuilder("x");
        sb.append(1).append("y");
        System.out.println(sb.toString());
        System.out.println(sb.length());

        ArrayList<String> list = new ArrayList<String>();
        list.add("alpha");
        list.add("beta");
        System.out.println(list.size());
        System.out.println(list.get(1));
        System.out.println(list.contains("alpha"));

        HashMap<String, Integer> map = new HashMap<String, Integer>();
        map.put("k", Integer.valueOf(9));
        System.out.println(map.get("k"));
        System.out.println(map.containsKey("k"));

        try {
            Objects.requireNonNull(null);
            System.out.println("no-throw");
        } catch (NullPointerException e) {
            System.out.println("npe");
        }

        Optional<String> empty = Optional.ofNullable(null);
        System.out.println(empty.isPresent());
        System.out.println(empty.orElse("def"));
        System.out.println(Optional.of("v").get());

        ByteArrayOutputStream baos = new ByteArrayOutputStream();
        PrintStream ps = new PrintStream(baos);
        ps.println("captured");
        System.out.println(baos.toString());

        final int[] box = new int[] {0};
        Thread t = new Thread(new Runnable() {
            public void run() {
                box[0] = 41;
                try {
                    Thread.sleep(1);
                } catch (InterruptedException e) {
                }
                box[0]++;
            }
        });
        t.start();
        t.join();
        System.out.println(box[0]);
        System.out.println(Thread.currentThread() != null);

        FileOutputStream fos = new FileOutputStream("fase2-out.txt");
        fos.write("hi-file".getBytes());
        fos.close();
        FileInputStream fin = new FileInputStream("fase2-out.txt");
        StringBuilder readBack = new StringBuilder();
        int c;
        while ((c = fin.read()) != -1) {
            readBack.append((char) c);
        }
        fin.close();
        System.out.println(readBack.toString());

        System.out.println(String.class.getName());
        Object o = "x";
        System.out.println(o.getClass().getSimpleName());
        System.out.println(Class.forName("java.lang.Math").getName());
        try {
            Class.forName("nope.Nope");
            System.out.println("no-throw");
        } catch (ClassNotFoundException e) {
            System.out.println("cnfe");
        }
        System.out.println(o instanceof String);

        int one = 1;
        int zero = 0;
        try {
            int z = one / zero;
            System.out.println(z);
        } catch (ArithmeticException e) {
            System.out.println("arith:" + e.getMessage());
        }

        try {
            System.out.println("try");
        } finally {
            System.out.println("fin");
        }

        int[] arr = new int[1];
        try {
            System.out.println(arr[5]);
        } catch (ArrayIndexOutOfBoundsException e) {
            System.out.println("aioobe");
        }

        System.err.println("err-line");
        System.out.println("fase2-done");
    }
}
