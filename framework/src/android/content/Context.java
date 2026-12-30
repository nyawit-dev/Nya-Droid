package android.content;

import android.content.res.Resources;

/** Minimal context (Fase 3 scope). Resources come from the host APK table. */
public class Context {
    public native Resources getResources();
}
