package com.dynamicisland.companion

import android.content.Context
import android.content.SharedPreferences
import android.content.res.Configuration
import android.graphics.PixelFormat
import android.graphics.Rect
import android.hardware.display.DisplayManager
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.provider.Settings as AndroidSettings
import android.view.Gravity
import android.view.View
import android.view.WindowManager

/** Live facts shown on the diagnostics card. */
object Status {
    @Volatile var listenerConnected = false
    @Volatile var mediaLine: String? = null
    @Volatile var lastError: String? = null
    @Volatile var cutoutLine: String = "unknown"
}

/**
 * Owns the overlay window. Runs as long as [OverlayService] (a foreground service) is alive,
 * so the island appears with only the "display over other apps" permission. Notification
 * access (via [IslandService]) additionally feeds it media and notifications.
 */
object Island : IslandView.Host {
    private var app: Context? = null
    private var wm: WindowManager? = null
    private var view: IslandView? = null
    private var lp: WindowManager.LayoutParams? = null
    private var st: Settings? = null
    private val main = Handler(Looper.getMainLooper())

    private var pendW = 0
    private var pendH = 0
    private var pendTouch = false

    var mediaHandler: ((Int) -> Unit)? = null
    var openMediaHandler: (() -> Unit)? = null
    var toastHandler: ((android.app.PendingIntent?) -> Unit)? = null

    val running get() = view != null

    private val prefListener = SharedPreferences.OnSharedPreferenceChangeListener { _, key ->
        if (key == "enabled") return@OnSharedPreferenceChangeListener
        main.post { reconfigure() }
    }

    fun canDraw(ctx: Context) = AndroidSettings.canDrawOverlays(ctx)

    fun start(ctx: Context): Boolean {
        if (view != null) return true
        val a = ctx.applicationContext
        if (!canDraw(a)) { Status.lastError = "Overlay permission missing"; return false }
        app = a
        st = Settings(a)
        wm = a.getSystemService(WindowManager::class.java)
        val s = st!!
        val v = IslandView(a, this, s)
        v.statusBarH = statusBarHeight(a)
        val p = WindowManager.LayoutParams(
            WindowManager.LayoutParams.WRAP_CONTENT, WindowManager.LayoutParams.WRAP_CONTENT,
            WindowManager.LayoutParams.TYPE_APPLICATION_OVERLAY,
            WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE or WindowManager.LayoutParams.FLAG_NOT_TOUCH_MODAL or
                WindowManager.LayoutParams.FLAG_LAYOUT_IN_SCREEN or WindowManager.LayoutParams.FLAG_LAYOUT_NO_LIMITS or
                WindowManager.LayoutParams.FLAG_NOT_TOUCHABLE,
            PixelFormat.TRANSLUCENT,
        )
        p.gravity = Gravity.TOP or Gravity.CENTER_HORIZONTAL
        p.title = "DynamicIsland"
        if (Build.VERSION.SDK_INT >= 30) p.layoutInDisplayCutoutMode = WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_ALWAYS
        else if (Build.VERSION.SDK_INT >= 28) p.layoutInDisplayCutoutMode = WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES
        readCutout(a, v, p)
        v.refreshGeometry()
        if (pendW > 0) {
            p.width = pendW; p.height = pendH
            if (pendTouch) p.flags = p.flags and WindowManager.LayoutParams.FLAG_NOT_TOUCHABLE.inv()
        }
        view = v; lp = p
        return try {
            wm!!.addView(v, p)
            s.sp.registerOnSharedPreferenceChangeListener(prefListener)
            Status.lastError = null
            updateVisibility()
            IslandService.instance?.pushMedia()
            true
        } catch (e: Exception) {
            Status.lastError = "Could not add overlay: ${e.javaClass.simpleName} ${e.message}"
            view = null; lp = null
            false
        }
    }

    fun stop() {
        val v = view ?: return
        runCatching { st?.sp?.unregisterOnSharedPreferenceChangeListener(prefListener) }
        runCatching { wm?.removeView(v) }
        view = null; lp = null; pendW = 0; pendH = 0
    }

    private fun reconfigure() {
        val v = view ?: return
        val a = app ?: return
        readCutout(a, v, lp ?: return)
        v.applySettings()
        v.refreshGeometry()
        updateVisibility()
    }

    // ---------- geometry ----------
    private fun statusBarHeight(ctx: Context): Float {
        val id = ctx.resources.getIdentifier("status_bar_height", "dimen", "android")
        return if (id > 0) ctx.resources.getDimensionPixelSize(id).toFloat() else 0f
    }

    private fun readCutout(ctx: Context, v: IslandView, p: WindowManager.LayoutParams) {
        val dm = ctx.resources.displayMetrics
        val port = ctx.resources.configuration.orientation != Configuration.ORIENTATION_LANDSCAPE
        val screenW = if (port) minOf(dm.widthPixels, dm.heightPixels) else maxOf(dm.widthPixels, dm.heightPixels)
        v.screenW = screenW.toFloat()
        v.cutoutW = 0f; v.cutoutH = 0f; v.cutoutCy = 0f; p.x = 0
        var rects: List<Rect>? = null
        runCatching {
            if (Build.VERSION.SDK_INT >= 31) {
                rects = ctx.getSystemService(DisplayManager::class.java).getDisplay(0)?.cutout?.boundingRects
            } else if (Build.VERSION.SDK_INT >= 30) {
                rects = wm?.maximumWindowMetrics?.windowInsets?.displayCutout?.boundingRects
            }
        }
        val top = rects?.filter { it.top <= 2 * dm.density && it.width() > 0 }?.minByOrNull { Math.abs(it.centerX() - screenW / 2) }
        if (top != null) {
            v.cutoutW = top.width().toFloat(); v.cutoutH = top.height().toFloat(); v.cutoutCy = top.exactCenterY()
            p.x = (top.exactCenterX() - screenW / 2f).toInt()
            Status.cutoutLine = "camera cut-out ${top.width()}×${top.height()}px"
        } else {
            Status.cutoutLine = "no cut-out detected (centred in status bar)"
        }
    }

    private fun updateVisibility() {
        val v = view ?: return
        val land = app?.resources?.configuration?.orientation == Configuration.ORIENTATION_LANDSCAPE
        v.visibility = if (land && st?.hideLandscape == true) View.GONE else View.VISIBLE
    }

    override fun configChanged() { main.post { reconfigure() } }

    // ---------- IslandView.Host ----------
    override fun applyWindow(wPx: Int, hPx: Int, touchable: Boolean) {
        val p = lp
        val v = view
        if (p == null || v == null) { pendW = wPx; pendH = hPx; pendTouch = touchable; return }
        p.width = wPx; p.height = hPx
        p.flags = if (touchable) p.flags and WindowManager.LayoutParams.FLAG_NOT_TOUCHABLE.inv() else p.flags or WindowManager.LayoutParams.FLAG_NOT_TOUCHABLE
        runCatching { wm?.updateViewLayout(v, p) }
    }

    override fun mediaCmd(cmd: Int) { mediaHandler?.invoke(cmd) }
    override fun openMediaApp() { openMediaHandler?.invoke() }
    override fun toastTap(pi: android.app.PendingIntent?) { runCatching { pi?.send() } }

    // ---------- inputs ----------
    fun setMedia(m: MediaInfo?) { view?.setMedia(m) }
    fun toast(t: ToastInfo, ms: Long) { view?.showToast(t, ms) }
}
