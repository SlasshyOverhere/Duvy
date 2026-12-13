package com.lagradost.cloudstream3;

import android.content.Context;

import java.util.Map;
import java.util.concurrent.ConcurrentHashMap;

/** Holds the host context and the cross-plugin key store providers use. */
public class CloudStreamApp {
    public static final Companion Companion = new Companion();

    public static final class Companion {
        private static Context context;
        private static final Map<String, Object> KEYS = new ConcurrentHashMap<>();

        public synchronized Context getContext() { return context; }
        public synchronized void setContext(Context context) { Companion.context = context; }

        public void setKey(String key, Object value) {
            if (key != null && value != null) KEYS.put(key, value);
        }

        public Object getKey(String key) {
            return key == null ? null : KEYS.get(key);
        }

        public void removeKey(String key) {
            if (key != null) KEYS.remove(key);
        }
    }
}
