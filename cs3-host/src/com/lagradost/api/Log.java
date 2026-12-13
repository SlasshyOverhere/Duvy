package com.lagradost.api;

/** Logging sink: provider log lines go to stderr, capped by the host caller. */
public final class Log {
    public static final Log INSTANCE = new Log();

    private Log() {}

    public void d(String tag, String message) { emit("d", tag, message); }
    public void e(String tag, String message) { emit("e", tag, message); }
    public void w(String tag, String message) { emit("w", tag, message); }
    public void i(String tag, String message) { emit("i", tag, message); }
    public void v(String tag, String message) { emit("v", tag, message); }
    public void wtf(String tag, String message) { emit("wtf", tag, message); }

    private void emit(String level, String tag, String message) {
        System.err.println("[" + level + "] " + (tag == null ? "" : tag) + ": " + message);
    }
}
