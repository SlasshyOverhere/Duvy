package dev.duvy.cs3;

import android.content.SharedPreferences;

import java.util.*;

/** In-memory SharedPreferences for the host process; one map per name. */
public final class MemorySharedPreferences implements SharedPreferences {
    private static final Map<String, MemorySharedPreferences> BY_NAME = new HashMap<>();
    private final Map<String, Object> values = new HashMap<>();

    public static synchronized MemorySharedPreferences forName(String name) {
        return BY_NAME.computeIfAbsent(name == null ? "" : name, n -> new MemorySharedPreferences());
    }

    @Override public Map<String, ?> getAll() { synchronized (values) { return new HashMap<>(values); } }
    @Override public String getString(String key, String def) { synchronized (values) { Object v = values.get(key); return v instanceof String s ? s : def; } }
    @Override public Set<String> getStringSet(String key, Set<String> def) { synchronized (values) { Object v = values.get(key); return v instanceof Set ? (Set<String>) v : def; } }
    @Override public int getInt(String key, int def) { synchronized (values) { Object v = values.get(key); return v instanceof Number n ? n.intValue() : def; } }
    @Override public long getLong(String key, long def) { synchronized (values) { Object v = values.get(key); return v instanceof Number n ? n.longValue() : def; } }
    @Override public float getFloat(String key, float def) { synchronized (values) { Object v = values.get(key); return v instanceof Number n ? n.floatValue() : def; } }
    @Override public boolean getBoolean(String key, boolean def) { synchronized (values) { Object v = values.get(key); return v instanceof Boolean b ? b : def; } }
    @Override public boolean contains(String key) { synchronized (values) { return values.containsKey(key); } }

    @Override public Editor edit() { return new EditorImpl(); }

    private final class EditorImpl implements Editor {
        private final Map<String, Object> puts = new HashMap<>();
        private final Set<String> removed = new HashSet<>();
        private boolean clear;

        @Override public Editor putString(String k, String v) { puts.put(k, v); removed.remove(k); return this; }
        @Override public Editor putStringSet(String k, Set<String> v) { puts.put(k, v); removed.remove(k); return this; }
        @Override public Editor putInt(String k, int v) { puts.put(k, v); removed.remove(k); return this; }
        @Override public Editor putLong(String k, long v) { puts.put(k, v); removed.remove(k); return this; }
        @Override public Editor putFloat(String k, float v) { puts.put(k, v); removed.remove(k); return this; }
        @Override public Editor putBoolean(String k, boolean v) { puts.put(k, v); removed.remove(k); return this; }
        @Override public Editor remove(String k) { removed.add(k); puts.remove(k); return this; }
        @Override public Editor clear() { clear = true; puts.clear(); removed.clear(); return this; }
        @Override public boolean commit() { apply(); return true; }
        @Override public void apply() {
            synchronized (values) {
                if (clear) values.clear();
                values.keySet().removeAll(removed);
                values.putAll(puts);
            }
        }
    }
}
