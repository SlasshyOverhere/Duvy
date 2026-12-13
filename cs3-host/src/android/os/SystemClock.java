package android.os;

public class SystemClock {
    public SystemClock() {}
    public static long uptimeMillis() { return System.currentTimeMillis(); }
    public long elapsedRealtime() { return System.currentTimeMillis(); }
}
