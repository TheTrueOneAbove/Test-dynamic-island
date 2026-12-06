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
            timer?.let { v.setTimer(it) }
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
        main.removeCallbacks(timerDone); timer = null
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
    override fun openAsk() {
        // Switch to the typing state now so the stretched island flows straight into it.
        setTyping("")
        app?.let { AskActivity.open(it) }
    }
    override fun closeAsk() { AskActivity.current?.finish(); endTyping() }
    override fun cancelAi() { Speech.stop() }

    // ---------- inputs ----------
    fun setMedia(m: MediaInfo?) { view?.setMedia(if (st?.featMedia == false) null else m) }
    fun toast(t: ToastInfo, ms: Long) {
        val s = st ?: return
        if (t.kind == 0 && !s.featNotify) return
        if (t.kind != 0 && !s.featBattery) return
        view?.showToast(t, ms)
    }

    // ---------- timer ----------
    private var timer: TimerInfo? = null
    private val timerDone = Runnable {
        timer = null
        view?.setTimer(null)
        view?.showToast(ToastInfo("Timer done", "Time's up", null, null, 1), 5000)
    }

    fun startTimer(seconds: Int, label: String = "Timer"): Boolean {
        if (st?.featTimer == false) return false
        val t = TimerInfo(label, seconds * 1000L)
        timer = t
        main.removeCallbacks(timerDone)
        main.postDelayed(timerDone, t.totalMs)
        view?.setTimer(t)
        return true
    }

    fun cancelTimer() {
        timer = null
        main.removeCallbacks(timerDone)
        view?.setTimer(null)
    }

    val timerRunning get() = timer != null

    // ---------- assistant ----------
    fun setTyping(text: String) { view?.setAi(AiState.Typing(text)) }

    fun endTyping() { if (view?.aiState is AiState.Typing) view?.setAi(AiState.Off) }

    /** Ask from the island: thinking orb, then the reply card (and voice, if enabled). */
    fun submit(question: String) {
        val s = st ?: return
        val q = question.trim()
        if (q.isEmpty()) { endTyping(); return }
        if (view?.aiState is AiState.Thinking) return // one question at a time
        Speech.stop()
        if (q == "/clear") { Ai.history.clear(); reply("Conversation cleared.", false); return }
        localIntent(q)?.let { reply(it, false); return }
        view?.setAi(AiState.Thinking)
        Ai.ask(s, q) { r ->
            r.onSuccess {
                reply(it, false)
                if (s.speak) app?.let { a -> Speech.say(a, it, s.keyFor("gemini")) }
            }.onFailure { reply(it.message ?: "Something went wrong.", true) }
        }
    }

    private fun reply(text: String, error: Boolean) {
        val ms = (4000 + text.length * 70L).coerceIn(5000, 25000)
        view?.setAi(AiState.Reply(text, error), ms)
    }

    /** A couple of things the island can do itself without the network. */
    private fun localIntent(q: String): String? {
        val m = parseTimer(q)
        if (m != null) {
            if (!startTimer(m)) return "Timers are turned off in the app."
            return "Timer set for ${spoken(m)}."
        }
        if (Regex("^(cancel|stop)( the)? timer", RegexOption.IGNORE_CASE).containsMatchIn(q)) {
            if (!timerRunning) return "There's no timer running."
            cancelTimer(); return "Timer cancelled."
        }
        return null
    }

    /** "timer 5 minutes", "set a timer for 90 seconds", "10 min timer", "timer for 1 hour" → seconds. */
    fun parseTimer(q: String): Int? {
        val u = "(h|hr|hrs|hour|hours|m|min|mins|minute|minutes|s|sec|secs|second|seconds)"
        val a = Regex("^(?:please )?(?:set |start )?(?:a |an )?(?:timer|countdown)(?: for| of)? (\\d{1,4}) ?$u\\b", RegexOption.IGNORE_CASE).find(q.trim())
        val b = Regex("^(?:please )?(?:set |start )?(?:a |an )?(\\d{1,4})[ -]?$u (?:timer|countdown)\\b", RegexOption.IGNORE_CASE).find(q.trim())
        val m = a ?: b ?: return null
        val n = m.groupValues[1].toInt()
        val mult = when (m.groupValues[2].lowercase()[0]) { 'h' -> 3600; 's' -> 1; else -> 60 }
        val sec = n.toLong() * mult
        return if (sec in 1..36_000) sec.toInt() else null
    }

    private fun spoken(sec: Int): String = when {
        sec % 3600 == 0 -> "${sec / 3600} hour${if (sec == 3600) "" else "s"}"
        sec % 60 == 0 -> "${sec / 60} minute${if (sec == 60) "" else "s"}"
        else -> "$sec seconds"
    }
}
