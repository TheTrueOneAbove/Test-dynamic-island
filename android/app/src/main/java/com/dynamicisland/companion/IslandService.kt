package com.dynamicisland.companion

import android.app.Notification
import android.app.PendingIntent
import android.content.*
import android.content.res.Configuration
import android.graphics.*
import android.media.MediaMetadata
import android.media.session.MediaController
import android.media.session.MediaSessionManager
import android.media.session.PlaybackState
import android.os.BatteryManager
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.provider.Settings as AndroidSettings
import android.service.notification.NotificationListenerService
import android.service.notification.StatusBarNotification
import android.view.Gravity
import android.view.WindowManager

/**
 * Hosts the overlay. Being a NotificationListenerService means one grant gives us
 * notifications AND active media sessions (YouTube, Spotify, Netflix, ...), and the
 * system binds/keeps it alive without a foreground-service notification.
 */
class IslandService : NotificationListenerService(), IslandView.Host {

    companion object {
        @Volatile var instance: IslandService? = null
    }

    private lateinit var wm: WindowManager
    private lateinit var st: Settings
    private var view: IslandView? = null
    private var lp: WindowManager.LayoutParams? = null
    private val main = Handler(Looper.getMainLooper())

    private var msm: MediaSessionManager? = null
    private var controllers: List<MediaController> = emptyList()
    private var active: MediaController? = null

    private val prefListener = SharedPreferences.OnSharedPreferenceChangeListener { _, _ -> main.post { view?.applySettings(); refreshMedia(); updateVisibility() } }

    private val sessionsListener = MediaSessionManager.OnActiveSessionsChangedListener { list -> main.post { setControllers(list ?: emptyList()) } }

    private val mediaCb = object : MediaController.Callback() {
        override fun onPlaybackStateChanged(state: PlaybackState?) { main.post { refreshMedia() } }
        override fun onMetadataChanged(metadata: MediaMetadata?) { main.post { refreshMedia() } }
        override fun onSessionDestroyed() { main.post { refreshMedia() } }
    }

    private val power = object : BroadcastReceiver() {
        override fun onReceive(c: Context, i: Intent) {
            val level = batteryLevel()
            when (i.action) {
                Intent.ACTION_POWER_CONNECTED -> view?.showToast(ToastInfo("Charging", "$level%", null, null, 1, level), 3000)
                Intent.ACTION_POWER_DISCONNECTED -> view?.showToast(ToastInfo("Unplugged", "$level%", null, null, 0, level), 2500)
                Intent.ACTION_BATTERY_LOW -> view?.showToast(ToastInfo("Battery low", "$level%", null, null, 2, level), 4000)
            }
        }
    }

    override fun onCreate() {
        super.onCreate()
        instance = this
        st = Settings(this)
        wm = getSystemService(WindowManager::class.java)
    }

    override fun onListenerConnected() {
        main.post {
            addOverlay()
            st.sp.registerOnSharedPreferenceChangeListener(prefListener)
            registerReceiver(power, IntentFilter().apply {
                addAction(Intent.ACTION_POWER_CONNECTED); addAction(Intent.ACTION_POWER_DISCONNECTED); addAction(Intent.ACTION_BATTERY_LOW)
            })
            msm = getSystemService(MediaSessionManager::class.java)
            try {
                val cn = ComponentName(this, IslandService::class.java)
                msm?.addOnActiveSessionsChangedListener(sessionsListener, cn, main)
                setControllers(msm?.getActiveSessions(cn) ?: emptyList())
            } catch (_: SecurityException) { }
        }
    }

    override fun onListenerDisconnected() {
        main.post { teardown() }
    }

    override fun onDestroy() {
        teardown()
        instance = null
        super.onDestroy()
    }

    private fun teardown() {
        runCatching { st.sp.unregisterOnSharedPreferenceChangeListener(prefListener) }
        runCatching { unregisterReceiver(power) }
        runCatching { msm?.removeOnActiveSessionsChangedListener(sessionsListener) }
        controllers.forEach { runCatching { it.unregisterCallback(mediaCb) } }
        controllers = emptyList(); active = null
        view?.let { runCatching { wm.removeView(it) } }
        view = null
    }

    // ---------- overlay ----------
    private fun addOverlay() {
        if (view != null) return
        if (!AndroidSettings.canDrawOverlays(this)) return
        val v = IslandView(this, this, st)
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
        readCutout(v, p)
        v.refreshGeometry() // cut-out known now: recompute the exact window size
        if (pendW > 0) {
            p.width = pendW; p.height = pendH
            if (pendTouch) p.flags = p.flags and WindowManager.LayoutParams.FLAG_NOT_TOUCHABLE.inv()
        }
        view = v; lp = p
        wm.addView(v, p)
        updateVisibility()
    }

    /** Finds the camera cut-out so the island can sit exactly over it. */
    private fun readCutout(v: IslandView, p: WindowManager.LayoutParams) {
        val bounds = if (Build.VERSION.SDK_INT >= 30) wm.currentWindowMetrics.bounds else Rect(0, 0, resources.displayMetrics.widthPixels, resources.displayMetrics.heightPixels)
        v.screenW = bounds.width().toFloat()
        if (Build.VERSION.SDK_INT >= 30) {
            val cut = wm.currentWindowMetrics.windowInsets.displayCutout
            val r = cut?.boundingRects?.filter { it.top <= 2 * resources.displayMetrics.density }?.minByOrNull { Math.abs(it.centerX() - bounds.width() / 2) }
            if (r != null) {
                v.cutoutW = r.width().toFloat(); v.cutoutH = r.height().toFloat(); v.cutoutCy = r.exactCenterY()
                p.x = (r.exactCenterX() - bounds.width() / 2f).toInt()
            }
        }
    }

    // The view computes its size during construction, before the LayoutParams exist; keep it.
    private var pendW = 0
    private var pendH = 0
    private var pendTouch = false

    override fun applyWindow(wPx: Int, hPx: Int, touchable: Boolean) {
        val p = lp
        val v = view
        if (p == null || v == null) { pendW = wPx; pendH = hPx; pendTouch = touchable; return }
        p.width = wPx; p.height = hPx
        p.flags = if (touchable) p.flags and WindowManager.LayoutParams.FLAG_NOT_TOUCHABLE.inv() else p.flags or WindowManager.LayoutParams.FLAG_NOT_TOUCHABLE
        runCatching { wm.updateViewLayout(v, p) }
    }

    override fun onConfigurationChanged(newConfig: Configuration) {
        super.onConfigurationChanged(newConfig)
        main.post { view?.let { v -> lp?.let { readCutout(v, it) }; v.applySettings() }; updateVisibility() }
    }

    private fun updateVisibility() {
        val v = view ?: return
        val land = resources.configuration.orientation == Configuration.ORIENTATION_LANDSCAPE
        v.visibility = if (land && st.hideLandscape) android.view.View.GONE else android.view.View.VISIBLE
    }

    // ---------- media ----------
    private fun setControllers(list: List<MediaController>) {
        controllers.forEach { runCatching { it.unregisterCallback(mediaCb) } }
        controllers = list
        list.forEach { runCatching { it.registerCallback(mediaCb, main) } }
        refreshMedia()
    }

    private val lastPosted = HashMap<String, Long>()
    private var lastArtKey: String? = null
    private var lastArt: Bitmap? = null
    private var lastAccent: Int? = null

    private fun refreshMedia() {
        val v = view ?: return
        val playing = controllers.firstOrNull { it.playbackState?.state == PlaybackState.STATE_PLAYING }
        val c = playing ?: controllers.firstOrNull { it.metadata?.getString(MediaMetadata.METADATA_KEY_TITLE) != null && it.playbackState?.state in listOf(PlaybackState.STATE_PAUSED, PlaybackState.STATE_BUFFERING) }
        active = c
        val md = c?.metadata
        val title = md?.getString(MediaMetadata.METADATA_KEY_TITLE) ?: md?.getString(MediaMetadata.METADATA_KEY_DISPLAY_TITLE)
        if (c == null || md == null || title.isNullOrEmpty()) { v.setMedia(null); return }
        val artist = md.getString(MediaMetadata.METADATA_KEY_ARTIST) ?: md.getString(MediaMetadata.METADATA_KEY_DISPLAY_SUBTITLE) ?: ""
        val key = "${c.packageName}|$title|$artist"
        if (key != lastArtKey) {
            lastArtKey = key
            val raw = md.getBitmap(MediaMetadata.METADATA_KEY_ALBUM_ART) ?: md.getBitmap(MediaMetadata.METADATA_KEY_ART) ?: md.getBitmap(MediaMetadata.METADATA_KEY_DISPLAY_ICON)
            lastArt = raw?.let { squareThumb(it, 160) }
            lastAccent = lastArt?.let { accentOf(it) }
        }
        val ps = c.playbackState
        v.setMedia(MediaInfo(title, artist, lastArt, lastAccent, ps?.state == PlaybackState.STATE_PLAYING, ps?.position?.coerceAtLeast(0) ?: 0, md.getLong(MediaMetadata.METADATA_KEY_DURATION)))
    }

    private fun squareThumb(src: Bitmap, size: Int): Bitmap {
        val s = minOf(src.width, src.height)
        val sq = Bitmap.createBitmap(src, (src.width - s) / 2, (src.height - s) / 2, s, s)
        return Bitmap.createScaledBitmap(sq, size, size, true)
    }

    private fun accentOf(b: Bitmap): Int? {
        val small = Bitmap.createScaledBitmap(b, 24, 24, true)
        var r = 0f; var g = 0f; var bl = 0f; var w = 0f
        for (y in 0 until 24) for (x in 0 until 24) {
            val c = small.getPixel(x, y)
            val mx = maxOf(Color.red(c), Color.green(c), Color.blue(c)) / 255f
            val mn = minOf(Color.red(c), Color.green(c), Color.blue(c)) / 255f
            val sat = if (mx > 0) (mx - mn) / mx else 0f
            val wt = sat * sat * mx + 0.001f
            r += Color.red(c) * wt; g += Color.green(c) * wt; bl += Color.blue(c) * wt; w += wt
        }
        if (small !== b) small.recycle()
        if (w <= 0f) return null
        var cr = r / w / 255f; var cg = g / w / 255f; var cb = bl / w / 255f
        val mx = maxOf(cr, cg, cb); val mn = minOf(cr, cg, cb)
        if (mx < 0.08f || (mx - mn) / mx < 0.18f) return null
        val k = (0.82f / mx).coerceIn(1f, 3f)
        cr = minOf(1f, cr * k); cg = minOf(1f, cg * k); cb = minOf(1f, cb * k)
        return Color.rgb((cr * 255).toInt(), (cg * 255).toInt(), (cb * 255).toInt())
    }

    override fun mediaCmd(cmd: Int) {
        val t = active?.transportControls ?: return
        when (cmd) {
            0 -> t.skipToPrevious()
            1 -> if (active?.playbackState?.state == PlaybackState.STATE_PLAYING) t.pause() else t.play()
            2 -> t.skipToNext()
        }
    }

    override fun openMediaApp() {
        runCatching { active?.sessionActivity?.send() }
    }

    override fun toastTap(pi: PendingIntent?) {
        runCatching { pi?.send() }
    }

    // ---------- notifications ----------
    override fun onNotificationPosted(sbn: StatusBarNotification) {
        val n = sbn.notification ?: return
        if (sbn.packageName == packageName) return
        // Calls are ongoing/foreground notifications, so test for them before the noise filter.
        val call = n.category == Notification.CATEGORY_CALL
        if (!call && n.flags and (Notification.FLAG_ONGOING_EVENT or Notification.FLAG_GROUP_SUMMARY or Notification.FLAG_FOREGROUND_SERVICE) != 0) return
        // Chat apps re-post the same notification as they update it; don't toast it repeatedly.
        val nowMs = android.os.SystemClock.elapsedRealtime()
        if (nowMs - (lastPosted[sbn.key] ?: -10_000L) < 3000L && !call) return
        lastPosted[sbn.key] = nowMs
        if (lastPosted.size > 64) lastPosted.entries.removeAll { nowMs - it.value > 60_000L }
        if (n.category == Notification.CATEGORY_TRANSPORT || n.category == Notification.CATEGORY_PROGRESS || n.category == Notification.CATEGORY_SERVICE || n.category == Notification.CATEGORY_STATUS) return
        val extras = n.extras ?: return
        val title = extras.getCharSequence(Notification.EXTRA_TITLE)?.toString() ?: return
        val body = (extras.getCharSequence(Notification.EXTRA_TEXT) ?: extras.getCharSequence(Notification.EXTRA_BIG_TEXT))?.toString() ?: ""
        val label = runCatching { packageManager.getApplicationLabel(packageManager.getApplicationInfo(sbn.packageName, 0)).toString() }.getOrDefault("")
        val icon = runCatching {
            val dr = packageManager.getApplicationIcon(sbn.packageName)
            val b = Bitmap.createBitmap(96, 96, Bitmap.Config.ARGB_8888)
            val cv = Canvas(b); dr.setBounds(0, 0, 96, 96); dr.draw(cv); b
        }.getOrNull()
        main.post {
            view?.showToast(ToastInfo(title.ifEmpty { label }, body.ifEmpty { label }, icon, n.contentIntent), if (call) 8000 else 4500)
        }
    }

    // ---------- misc ----------
    private fun batteryLevel(): Int {
        val bm = getSystemService(BatteryManager::class.java)
        return bm.getIntProperty(BatteryManager.BATTERY_PROPERTY_CAPACITY)
    }

    fun preview() {
        main.post { view?.showToast(ToastInfo("Dynamic Island", "Notifications look like this.", null, null), 4000) }
    }
}
