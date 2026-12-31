package android.app;

import android.content.Context;
import android.content.Intent;
import android.os.Bundle;
import android.view.KeyEvent;
import android.view.MotionEvent;
import android.view.View;

/** Activity driven by the engine through the full lifecycle:
 *  onCreate -> onStart -> onResume, onPause -> onStop when
 *  backgrounded (home/lock/system screen), onRestart -> onStart ->
 *  onResume when brought back, and onPause -> onStop -> onDestroy on
 *  finish. Touch streams enter through dispatchTouchEvent (content
 *  view first, then onTouchEvent), keys through dispatchKeyEvent
 *  (content view first, then onKeyDown/onKeyUp; BACK defaults to
 *  onBackPressed). `finish()` is host-notified. */
public class Activity extends Context {
    private View contentView;
    private Intent intent;

    public Activity() {
    }

    public Intent getIntent() {
        return intent;
    }

    public void setIntent(Intent newIntent) {
        this.intent = newIntent;
    }

    protected void onCreate(Bundle savedInstanceState) {
    }

    protected void onStart() {
    }

    protected void onRestart() {
    }

    protected void onResume() {
    }

    protected void onPause() {
    }

    protected void onStop() {
    }

    protected void onDestroy() {
    }

    public boolean dispatchTouchEvent(MotionEvent event) {
        if (contentView != null && contentView.dispatchTouchEvent(event)) {
            return true;
        }
        return onTouchEvent(event);
    }

    public boolean onTouchEvent(MotionEvent event) {
        return false;
    }

    public boolean dispatchKeyEvent(KeyEvent event) {
        if (contentView != null && contentView.dispatchKeyEvent(event)) {
            return true;
        }
        if (event.getAction() == KeyEvent.ACTION_DOWN) {
            return onKeyDown(event.getKeyCode(), event);
        }
        return onKeyUp(event.getKeyCode(), event);
    }

    public boolean onKeyDown(int keyCode, KeyEvent event) {
        if (keyCode == KeyEvent.KEYCODE_BACK && event.getRepeatCount() == 0) {
            onBackPressed();
            return true;
        }
        return false;
    }

    public boolean onKeyUp(int keyCode, KeyEvent event) {
        return false;
    }

    public void onBackPressed() {
        finish();
    }

    /** Host-notified: the engine then drives onPause/onStop/onDestroy. */
    public native void finish();

    public void setContentView(View view) {
        this.contentView = view;
    }

    public View getContentView() {
        return contentView;
    }
}
