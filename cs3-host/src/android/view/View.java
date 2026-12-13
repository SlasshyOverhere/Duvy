package android.view;

public class View {
    public interface OnClickListener {
        void onClick(View v);
    }

    public interface OnTouchListener {
        boolean onTouch(View v, android.view.MotionEvent event);
    }

    public interface OnFocusChangeListener {
        void onFocusChange(View v, boolean hasFocus);
    }

    public View() {}
    public android.view.ViewGroup.LayoutParams getLayoutParams() { return null; }
    public void requestLayout() {  }
    public void setBackground(android.graphics.drawable.Drawable a0) {  }
    public void setBackgroundColor(int a0) {  }
    public void setLayoutParams(android.view.ViewGroup.LayoutParams a0) {  }
    public void setPadding(int a0, int a1, int a2, int a3) {  }
}
