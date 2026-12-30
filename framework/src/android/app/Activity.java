package android.app;

import android.content.Context;
import android.os.Bundle;
import android.view.View;

/** Minimal activity (Fase 3). The engine drives onCreate/onResume and
 *  reads back the content view set here. `finish()` is host-notified. */
public class Activity extends Context {
    private View contentView;

    public Activity() {
    }

    protected void onCreate(Bundle savedInstanceState) {
    }

    protected void onResume() {
    }

    public void onBackPressed() {
        finish();
    }

    public native void finish();

    public void setContentView(View view) {
        this.contentView = view;
    }

    public View getContentView() {
        return contentView;
    }
}
