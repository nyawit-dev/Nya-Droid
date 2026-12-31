package android.os;

import java.util.ArrayList;

/** Clean-room minimal Handler for deferred UI Runnables. */
public class Handler {
    private static class Scheduled {
        final Runnable task;
        final long dueMs;

        Scheduled(Runnable task, long dueMs) {
            this.task = task;
            this.dueMs = dueMs;
        }
    }

    private final ArrayList<Scheduled> queue = new ArrayList<Scheduled>();

    public Handler() {
    }

    public boolean post(Runnable r) {
        return postDelayed(r, 0L);
    }

    public boolean postDelayed(Runnable r, long delayMillis) {
        if (r == null) {
            return false;
        }
        long d = delayMillis < 0L ? 0L : delayMillis;
        queue.add(new Scheduled(r, System.currentTimeMillis() + d));
        return true;
    }

    public void removeCallbacks(Runnable r) {
        for (int i = queue.size() - 1; i >= 0; i--) {
            if (queue.get(i).task == r) {
                queue.remove(i);
            }
        }
    }

    /** Drain and run all tasks due at or before `nowMs`. */
    public int drainDue(long nowMs) {
        int ran = 0;
        for (int i = 0; i < queue.size(); ) {
            Scheduled s = queue.get(i);
            if (s.dueMs <= nowMs) {
                queue.remove(i);
                s.task.run();
                ran++;
            } else {
                i++;
            }
        }
        return ran;
    }
}
