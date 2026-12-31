package android.view;

/** Hardware/software key event delivered as ACTION_DOWN (with
 *  auto-repeat: getRepeatCount() grows while the key is held) followed
 *  by ACTION_UP. Times are uptime milliseconds. */
public class KeyEvent {
    public static final int ACTION_DOWN = 0;
    public static final int ACTION_UP = 1;

    public static final int KEYCODE_HOME = 3;
    public static final int KEYCODE_BACK = 4;
    public static final int KEYCODE_0 = 7;
    public static final int KEYCODE_9 = 16;
    public static final int KEYCODE_DPAD_UP = 19;
    public static final int KEYCODE_DPAD_DOWN = 20;
    public static final int KEYCODE_DPAD_LEFT = 21;
    public static final int KEYCODE_DPAD_RIGHT = 22;
    public static final int KEYCODE_DPAD_CENTER = 23;
    public static final int KEYCODE_VOLUME_UP = 24;
    public static final int KEYCODE_VOLUME_DOWN = 25;
    public static final int KEYCODE_POWER = 26;
    public static final int KEYCODE_A = 29;
    public static final int KEYCODE_Z = 54;
    public static final int KEYCODE_TAB = 61;
    public static final int KEYCODE_SPACE = 62;
    public static final int KEYCODE_ENTER = 66;
    public static final int KEYCODE_DEL = 67;
    public static final int KEYCODE_MENU = 82;
    public static final int KEYCODE_SEARCH = 84;
    public static final int KEYCODE_ESCAPE = 111;
    public static final int KEYCODE_FORWARD_DEL = 112;
    public static final int KEYCODE_MOVE_HOME = 122;
    public static final int KEYCODE_MOVE_END = 123;
    public static final int KEYCODE_APP_SWITCH = 187;

    private final long downTime;
    private final long eventTime;
    private final int action;
    private final int keyCode;
    private final int repeatCount;
    private final int metaState;
    private final int unicodeChar;

    public KeyEvent(long downTime, long eventTime, int action, int keyCode,
                    int repeatCount, int metaState, int unicodeChar) {
        this.downTime = downTime;
        this.eventTime = eventTime;
        this.action = action;
        this.keyCode = keyCode;
        this.repeatCount = repeatCount;
        this.metaState = metaState;
        this.unicodeChar = unicodeChar;
    }

    public KeyEvent(int action, int keyCode) {
        this(0, 0, action, keyCode, 0, 0, 0);
    }

    public int getAction() {
        return action;
    }

    public int getKeyCode() {
        return keyCode;
    }

    public int getRepeatCount() {
        return repeatCount;
    }

    public int getMetaState() {
        return metaState;
    }

    /** Character this key produces, or 0 for non-printing keys. */
    public int getUnicodeChar() {
        return unicodeChar;
    }

    public long getDownTime() {
        return downTime;
    }

    public long getEventTime() {
        return eventTime;
    }

    public boolean isPrintingKey() {
        return unicodeChar != 0;
    }
}
