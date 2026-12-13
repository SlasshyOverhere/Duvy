package android.os;

import java.util.HashMap;
import java.util.Map;

public class Bundle {
    private final Map<String, Object> values = new HashMap<>();

    public Bundle() {}

    public void putString(String key, String value) { values.put(key, value); }
    public String getString(String key) { Object v = values.get(key); return v instanceof String s ? s : null; }
    public void putInt(String key, int value) { values.put(key, value); }
    public int getInt(String key, int def) { Object v = values.get(key); return v instanceof Number n ? n.intValue() : def; }
    public void putBoolean(String key, boolean value) { values.put(key, value); }
    public boolean getBoolean(String key, boolean def) { Object v = values.get(key); return v instanceof Boolean b ? b : def; }
    public boolean containsKey(String key) { return values.containsKey(key); }
}
