package com.lagradost.cloudstream3;

import com.lagradost.nicehttp.Requests;

/** Upstream exposes the shared HTTP client as `app` from the main activity file. */
public final class MainActivityKt {
    private static final Requests APP = new Requests();

    private MainActivityKt() {}

    public static Requests getApp() {
        return APP;
    }
}
