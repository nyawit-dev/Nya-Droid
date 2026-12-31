package android.content;

import android.os.SystemServices;
import java.util.ArrayList;

/** Shared clipboard between the device shell and the app: text the
 *  shell pastes is readable here, and text the app sets here is
 *  pulled back to the shell clipboard by the engine. */
public class ClipboardManager {
    public interface OnPrimaryClipChangedListener {
        void onPrimaryClipChanged();
    }

    private final ArrayList<OnPrimaryClipChangedListener> listeners =
            new ArrayList<OnPrimaryClipChangedListener>();

    public ClipData getPrimaryClip() {
        String text = SystemServices.clipboardText();
        if (text == null || text.length() == 0) {
            return null;
        }
        return ClipData.newPlainText("clipboard", text);
    }

    public void setPrimaryClip(ClipData clip) {
        CharSequence text = null;
        if (clip != null && clip.getItemCount() > 0) {
            text = clip.getItemAt(0).getText();
        }
        SystemServices.setClipboardText(text == null ? "" : text.toString());
    }

    public boolean hasPrimaryClip() {
        String text = SystemServices.clipboardText();
        return text != null && text.length() > 0;
    }

    public void addPrimaryClipChangedListener(OnPrimaryClipChangedListener listener) {
        if (listener != null && !listeners.contains(listener)) {
            listeners.add(listener);
        }
    }

    public void removePrimaryClipChangedListener(OnPrimaryClipChangedListener listener) {
        listeners.remove(listener);
    }

    /** Called by the SystemServices bridge when the clip changes. */
    public void notifyPrimaryClipChanged() {
        for (int i = 0; i < listeners.size(); i++) {
            listeners.get(i).onPrimaryClipChanged();
        }
    }
}
