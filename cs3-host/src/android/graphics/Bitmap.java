package android.graphics;

public class Bitmap {
    public enum CompressFormat { JPEG, PNG, WEBP }

    public enum Config { ALPHA_8, RGB_565, ARGB_8888, RGBA_F16 }

    public Bitmap() {}
    public boolean compress(android.graphics.Bitmap.CompressFormat a0, int a1, java.io.OutputStream a2) { return false; }
    public android.graphics.Bitmap createBitmap(int a0, int a1, android.graphics.Bitmap.Config a2) { return null; }
    public void getPixels(int[] a0, int a1, int a2, int a3, int a4, int a5, int a6) {  }
    public void recycle() {  }
}
