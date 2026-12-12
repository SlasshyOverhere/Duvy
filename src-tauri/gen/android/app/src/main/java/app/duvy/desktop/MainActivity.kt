package app.duvy.desktop

import android.content.Context
import android.graphics.PixelFormat
import android.os.Bundle
import android.view.Surface
import android.view.SurfaceHolder
import android.view.SurfaceView
import android.view.View
import android.view.ViewGroup
import androidx.activity.enableEdgeToEdge

/**
 * Tauri shell plus the mpv video surface: a full-screen [SurfaceView] sits
 * behind the WebView, which stays transparent so mpv's picture shows through
 * while the player route is open (every other screen paints its own
 * background over it).
 */
class MainActivity : TauriActivity(), SurfaceHolder.Callback {
  private external fun nativeAttachSurface(
    surface: Surface,
    context: Context,
    width: Int,
    height: Int
  )

  private external fun nativeSurfaceChanged(width: Int, height: Int)

  private external fun nativeDetachSurface()

  private external fun nativeInitVerifier(context: Context)

  private var surfaceInstalled = false
  private var installAttempts = 0

  override fun onCreate(savedInstanceState: Bundle?) {
    enableEdgeToEdge()
    super.onCreate(savedInstanceState)
    // Registers the JavaVM with the FFmpeg statically linked into libmpv.so;
    // Rust also registers via dlsym, so a failure here is not fatal.
    try {
      System.loadLibrary("mediakitandroidhelper")
    } catch (_: UnsatisfiedLinkError) {
    }
    // The WebView is created by the Rust/plugin side during onCreate, so the
    // content view may not hold it yet; post until the hierarchy settles.
    window.decorView.post {
      try {
        nativeInitVerifier(applicationContext)
      } catch (_: UnsatisfiedLinkError) {
      }
      installSurfaceView()
    }
  }

  // The WebView lands in the content frame after onCreate (Rust-driven), so
  // poll briefly until it exists instead of assuming it is already there.
  private fun installSurfaceView() {
    if (surfaceInstalled) return
    val root = findViewById<ViewGroup>(android.R.id.content)
    val webView = root?.getChildAt(0)
    if (root == null || webView == null) {
      if (++installAttempts < 200) {
        window.decorView.postDelayed({ installSurfaceView() }, 50)
      }
      return
    }
    val surfaceView = SurfaceView(this)
    surfaceView.holder.addCallback(this)
    surfaceView.holder.setFormat(PixelFormat.OPAQUE)
    val matchParent = ViewGroup.LayoutParams(
      ViewGroup.LayoutParams.MATCH_PARENT,
      ViewGroup.LayoutParams.MATCH_PARENT
    )
    root.removeView(webView)
    root.addView(surfaceView, 0, matchParent)
    root.addView(webView, 1, matchParent)
    webView.setBackgroundColor(0)
    webView.setLayerType(View.LAYER_TYPE_HARDWARE, null)
    surfaceInstalled = true
  }

  override fun surfaceCreated(holder: SurfaceHolder) {
    val frame = holder.surfaceFrame
    nativeAttachSurface(holder.surface, applicationContext, frame.width(), frame.height())
  }

  override fun surfaceChanged(holder: SurfaceHolder, format: Int, width: Int, height: Int) {
    nativeSurfaceChanged(width, height)
  }

  override fun surfaceDestroyed(holder: SurfaceHolder) {
    nativeDetachSurface()
  }
}
