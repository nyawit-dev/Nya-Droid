/** GC stress for Fase 2: allocates many short-lived strings/builders.
 *  The checksum is an independent oracle recomputed in the Rust test
 *  as sum over i of (len("v"+i) + len("v"+i+i+i)) = sum of (2 + 5*digits(i)). */
public class StressMain {
    public static void main(String[] args) {
        long checksum = 0;
        for (int i = 0; i < 3000; i++) {
            String s = "v" + i;
            StringBuilder b = new StringBuilder(s);
            b.append(i);
            b.append(i);
            b.append(i);
            checksum += b.toString().length() + s.length();
            if (i % 3 == 0) {
                String dead = "dead-" + i;
                String tmp = new StringBuilder(dead).append(dead).toString();
                if (tmp.length() < 0) {
                    System.out.println("unreachable");
                }
            }
        }
        System.out.println(checksum);
    }
}
