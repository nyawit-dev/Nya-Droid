package android.app;

import android.content.Context;

/** Clean-room AlertDialog with fluent Builder API. */
public class AlertDialog {
    public interface OnClickListener {
        void onClick(AlertDialog dialog, int which);
    }

    public static final int BUTTON_POSITIVE = -1;
    public static final int BUTTON_NEGATIVE = -2;

    private final CharSequence title;
    private final CharSequence message;
    private final CharSequence positiveText;
    private final CharSequence negativeText;
    private final OnClickListener positiveListener;
    private final OnClickListener negativeListener;
    private boolean showing = false;

    private AlertDialog(
            CharSequence title,
            CharSequence message,
            CharSequence positiveText,
            OnClickListener positiveListener,
            CharSequence negativeText,
            OnClickListener negativeListener) {
        this.title = title;
        this.message = message;
        this.positiveText = positiveText;
        this.positiveListener = positiveListener;
        this.negativeText = negativeText;
        this.negativeListener = negativeListener;
    }

    public void show() {
        showing = true;
    }

    public void dismiss() {
        showing = false;
    }

    public boolean isShowing() {
        return showing;
    }

    public CharSequence getTitle() {
        return title;
    }

    public CharSequence getMessage() {
        return message;
    }

    public void clickPositive() {
        if (positiveListener != null) {
            positiveListener.onClick(this, BUTTON_POSITIVE);
        }
        dismiss();
    }

    public void clickNegative() {
        if (negativeListener != null) {
            negativeListener.onClick(this, BUTTON_NEGATIVE);
        }
        dismiss();
    }

    public CharSequence getPositiveText() {
        return positiveText;
    }

    public CharSequence getNegativeText() {
        return negativeText;
    }

    public static class Builder {
        private final Context context;
        private CharSequence title;
        private CharSequence message;
        private CharSequence positiveText;
        private CharSequence negativeText;
        private OnClickListener positiveListener;
        private OnClickListener negativeListener;

        public Builder(Context context) {
            this.context = context;
        }

        public Builder setTitle(CharSequence title) {
            this.title = title;
            return this;
        }

        public Builder setMessage(CharSequence message) {
            this.message = message;
            return this;
        }

        public Builder setPositiveButton(CharSequence text, OnClickListener listener) {
            this.positiveText = text;
            this.positiveListener = listener;
            return this;
        }

        public Builder setNegativeButton(CharSequence text, OnClickListener listener) {
            this.negativeText = text;
            this.negativeListener = listener;
            return this;
        }

        public AlertDialog create() {
            return new AlertDialog(
                    title, message, positiveText, positiveListener, negativeText, negativeListener);
        }

        public AlertDialog show() {
            AlertDialog dialog = create();
            dialog.show();
            return dialog;
        }
    }
}
