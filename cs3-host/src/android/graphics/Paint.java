package android.graphics;

public class Paint {
    public enum Style { FILL, STROKE, FILL_AND_STROKE }

    public enum Join { MITER, ROUND, BEVEL }

    public Paint() {}

    public Paint(int flags) {}
    public void setAlpha(int a0) {  }
    public void setColor(int a0) {  }
    public android.graphics.ColorFilter setColorFilter(android.graphics.ColorFilter a0) { return null; }
    public void setStrokeJoin(android.graphics.Paint.Join a0) {  }
    public void setStrokeWidth(float a0) {  }
    public void setStyle(android.graphics.Paint.Style a0) {  }
}
