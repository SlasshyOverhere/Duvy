package com.lagradost.cloudstream3;

import android.app.Activity;

/** Headless stand-in: providers that ask for an activity get an inert one. */
public class CommonActivity {
    public static final CommonActivity INSTANCE = new CommonActivity();
    private static final Activity ACTIVITY = new Activity();

    public Activity getActivity() {
        return ACTIVITY;
    }
}
