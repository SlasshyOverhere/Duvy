package android.webkit;

public class WebView {
    public interface FindListener {
        void onFindResult(int activeMatchIndex, int numberOfMatches, boolean isDone);
    }

    public WebView() {}

    public WebView(android.content.Context context) {}
    public void clearMatches() {  }
    public void destroy() {  }
    public boolean dispatchKeyEvent(android.view.KeyEvent a0) { return false; }
    public boolean dispatchTouchEvent(android.view.MotionEvent a0) { return false; }
    public void draw(android.graphics.Canvas a0) {  }
    public void evaluateJavascript(java.lang.String a0, android.webkit.ValueCallback a1) {  }
    public void findAllAsync(java.lang.String a0) {  }
    public android.content.Context getContext() { return null; }
    public int getHeight() { return 0; }
    public int getProgress() { return 0; }
    public float getScale() { return 0f; }
    public android.webkit.WebSettings getSettings() { return null; }
    public java.lang.String getTitle() { return null; }
    public java.lang.String getUrl() { return null; }
    public int getWidth() { return 0; }
    public android.os.IBinder getWindowToken() { return null; }
    public boolean hasFocus() { return false; }
    public boolean isAttachedToWindow() { return false; }
    public void loadUrl(java.lang.String a0) {  }
    public boolean postDelayed(java.lang.Runnable a0, long a1) { return false; }
    public void reload() {  }
    public boolean requestFocus() { return false; }
    public void scrollBy(int a0, int a1) {  }
    public void setBackgroundColor(int a0) {  }
    public void setFindListener(android.webkit.WebView.FindListener a0) {  }
    public void setFocusable(boolean a0) {  }
    public void setFocusableInTouchMode(boolean a0) {  }
    public void setLayerType(int a0, android.graphics.Paint a1) {  }
    public void setOnTouchListener(android.view.View.OnTouchListener a0) {  }
    public void setWebChromeClient(android.webkit.WebChromeClient a0) {  }
    public void setWebViewClient(android.webkit.WebViewClient a0) {  }
    public void stopLoading() {  }
}
