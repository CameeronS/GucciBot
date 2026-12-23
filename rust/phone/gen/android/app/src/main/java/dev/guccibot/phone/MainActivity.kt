package dev.guccibot.phone

import android.content.res.Configuration
import android.graphics.Color
import android.os.Bundle
import android.view.View
import android.webkit.JavascriptInterface
import android.webkit.WebView
import androidx.activity.OnBackPressedCallback
import androidx.activity.enableEdgeToEdge
import androidx.core.view.ViewCompat
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat

/** The window around the page. The page itself is in rust/app/ui, and everything else in rust/phone/src. */
class MainActivity : TauriActivity() {
  /** What's behind the page and the system's bars. */
  private val room: View get() = findViewById(android.R.id.content)

  override fun onCreate(savedInstanceState: Bundle?) {
    enableEdgeToEdge()
    super.onCreate(savedInstanceState)
    room.setBackgroundColor(plain())
    // Not every version of Android's browser tells a page about the bars and the keyboard, so the page only gets the
    // room that's free. It then has nothing to keep clear of itself.
    ViewCompat.setOnApplyWindowInsetsListener(room) { view, insets ->
      val taken = insets.getInsets(
        WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout() or WindowInsetsCompat.Type.ime()
      )
      view.setPadding(taken.left, taken.top, taken.right, taken.bottom)
      WindowInsetsCompat.CONSUMED
    }
  }

  override fun onWebViewCreate(webView: WebView) {
    super.onWebViewCreate(webView)
    webView.setBackgroundColor(plain())
    webView.addJavascriptInterface(Bars(), "GucciBotBars")
    onBackPressedDispatcher.addCallback(this, object : OnBackPressedCallback(true) {
      override fun handleOnBackPressed() {
        webView.evaluateJavascript("window.guccibotPhone?.back?.() ?? false") { wasOpen ->
          // The app stays as it is for when the user comes back.
          if (wasOpen != "true") moveTaskToBack(true)
        }
      }
    })
  }

  /** The page's color before it has loaded. */
  private fun plain(): Int {
    val night = resources.configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK
    return if (night == Configuration.UI_MODE_NIGHT_YES) Color.rgb(12, 12, 14) else Color.rgb(242, 242, 243)
  }

  /** What the page can call. */
  inner class Bars {
    /** Has the bars look like the page, whose theme can be another one than the phone's. `color` is as in CSS. */
    @JavascriptInterface
    fun wear(color: String, isDark: Boolean) {
      val parts = Regex("\\d+").findAll(color).take(3).map { it.value.toInt().coerceIn(0, 255) }.toList()
      if (!color.startsWith("rgb") || parts.size < 3) return
      runOnUiThread {
        room.setBackgroundColor(Color.rgb(parts[0], parts[1], parts[2]))
        WindowCompat.getInsetsController(window, room).apply {
          isAppearanceLightStatusBars = !isDark
          isAppearanceLightNavigationBars = !isDark
        }
      }
    }
  }
}
