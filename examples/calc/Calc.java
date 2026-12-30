public class Calc {
    public static void main(String[] args) {
        int sum = 0;
        for (int i = 1; i <= 5; i++) {
            sum += i;
        }
        System.out.println(sum);
        if (sum == 15) {
            System.out.println("ok");
        } else {
            System.out.println("wrong");
        }
    }
}
