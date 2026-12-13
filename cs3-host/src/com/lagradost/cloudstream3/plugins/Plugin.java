package com.lagradost.cloudstream3.plugins;

public abstract class Plugin {
    public static final int $stable = 0;

    public void load() {}

    /** Newer plugin API entry point; host passes its headless context. */
    public void load(android.content.Context context) {}
}
