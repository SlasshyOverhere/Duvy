package android.view;

public class ViewGroup {
    public static class LayoutParams {
        public int width;
        public int height;

        public LayoutParams(int width, int height) {
            this.width = width;
            this.height = height;
        }

        public LayoutParams() {}
    }

    public ViewGroup() {}
    public void addView(android.view.View a0, int a1, android.view.ViewGroup.LayoutParams a2) {  }
    public void removeView(android.view.View a0) {  }
}
