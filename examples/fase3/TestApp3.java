import android.content.Context;
import android.view.MotionEvent;
import android.view.View;
import android.widget.Button;
import android.widget.ImageView;
import android.widget.LinearLayout;
import android.widget.TextView;

/** Fase 3 view-system test app (headless-verified in crates/vm/tests/fase3.rs).
 *  `rootView` is retained in a static field so the Rust test can draw the
 *  hierarchy into a framebuffer after main() returns. */
public class TestApp3 {
    public static View rootView;

    public static void main(String[] args) {
        Context ctx = new Context();

        LinearLayout root = new LinearLayout(ctx);
        root.setOrientation(LinearLayout.VERTICAL);
        root.setBackgroundColor(0xFFFFFFFF);

        TextView tv = new TextView(ctx);
        tv.setText("Hello UI");

        final int[] clicks = new int[] {0};
        Button btn = new Button(ctx);
        btn.setText("Tap me");
        btn.setOnClickListener(new View.OnClickListener() {
            public void onClick(View v) {
                clicks[0]++;
            }
        });

        ImageView iv = new ImageView(ctx);

        root.addView(tv);
        root.addView(btn);
        root.addView(iv);

        int wSpec = View.MeasureSpec.makeMeasureSpec(360, View.MeasureSpec.EXACTLY);
        int hSpec = View.MeasureSpec.makeMeasureSpec(640, View.MeasureSpec.EXACTLY);
        root.measure(wSpec, hSpec);
        root.layout(0, 0, 360, 640);

        System.out.println(root.getMeasuredWidth() + "x" + root.getMeasuredHeight());
        System.out.println(btn.getTop());
        System.out.println(btn.getHeight());
        System.out.println(tv.getMeasuredWidth());

        root.dispatchTouchEvent(MotionEvent.obtain(MotionEvent.ACTION_DOWN, 10, 24));
        root.dispatchTouchEvent(MotionEvent.obtain(MotionEvent.ACTION_UP, 10, 24));
        System.out.println(clicks[0]);

        rootView = root;
        System.out.println("done-" + clicks[0]);
    }
}
