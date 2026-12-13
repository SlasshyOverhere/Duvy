package android.os;

/** Runs posted work immediately on the calling thread. */
public class Handler {
    public Handler() {}

    public Handler(Looper looper) {}

    public boolean post(Runnable runnable) {
        if (runnable != null) runnable.run();
        return true;
    }

    public boolean postDelayed(Runnable runnable, long delayMillis) {
        if (runnable != null) runnable.run();
        return true;
    }

    public void removeCallbacks(Runnable runnable) {}

    public void removeCallbacksAndMessages(Object token) {}
}
