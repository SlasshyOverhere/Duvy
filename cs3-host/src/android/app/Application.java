package android.app;

public class Application {
    public interface ActivityLifecycleCallbacks {
        void onActivityCreated(android.app.Activity activity, android.os.Bundle savedInstanceState);
        void onActivityStarted(android.app.Activity activity);
        void onActivityResumed(android.app.Activity activity);
        void onActivityPaused(android.app.Activity activity);
        void onActivityStopped(android.app.Activity activity);
        void onActivitySaveInstanceState(android.app.Activity activity, android.os.Bundle outState);
        void onActivityDestroyed(android.app.Activity activity);
    }

    public Application() {}
    public void registerActivityLifecycleCallbacks(android.app.Application.ActivityLifecycleCallbacks a0) {  }
    public void unregisterActivityLifecycleCallbacks(android.app.Application.ActivityLifecycleCallbacks a0) {  }
}
