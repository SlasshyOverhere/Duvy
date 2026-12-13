package android.content;

import android.content.res.Resources;
import dev.duvy.cs3.MemorySharedPreferences;

/** Headless context: preferences work, everything else is inert. */
public class Context {
    public static final int MODE_PRIVATE = 0;

    private static final Context INSTANCE = new Context();
    private static final Resources RESOURCES = new Resources();

    public static Context getInstance() {
        return INSTANCE;
    }

    public Context getApplicationContext() {
        return this;
    }

    public Context getBaseContext() {
        return this;
    }

    public SharedPreferences getSharedPreferences(String name, int mode) {
        return MemorySharedPreferences.forName(name);
    }

    public Resources getResources() {
        return RESOURCES;
    }

    public Object getSystemService(String name) {
        return null;
    }

    public String getPackageName() {
        return "duvy.cs3.host";
    }

    public void startActivity(Intent intent) {
        // Headless: nowhere to start activities.
    }
}
