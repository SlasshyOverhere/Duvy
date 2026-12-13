package com.lagradost.cloudstream3.utils;

import android.content.Context;
import android.content.SharedPreferences;
import dev.duvy.cs3.MemorySharedPreferences;

/** Preference access backed by the in-memory store. */
public final class DataStore {
    public static final DataStore INSTANCE = new DataStore();

    private DataStore() {}

    public SharedPreferences getSharedPrefs(Context context) {
        return MemorySharedPreferences.forName("cloudstream");
    }
}
