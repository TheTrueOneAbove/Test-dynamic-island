package com.dynamicisland.companion

import android.app.Notification
import android.app.PendingIntent
import android.content.*
import android.graphics.*
import android.media.MediaMetadata
import android.media.session.MediaController
import android.media.session.MediaSessionManager
import android.media.session.PlaybackState
import android.os.BatteryManager
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.service.notification.NotificationListenerService
import android.service.notification.StatusBarNotification

/**
 * Optional data source. Granting notification access lets the island show music/video
 * (media sessions) and notifications. The overlay itself lives in [Island].
 */
class IslandService : NotificationListenerService() {

    companion object {
        @Volatile var instance: IslandService? = null
    }

    private val main = Handler(Looper.getMainLooper())
    private var msm: MediaSessionManager? = null
    private var controllers: List<MediaController> = emptyList()
    private var active: MediaController? = null
    private val lastPosted = HashMap<String, Long>()
    private var lastArtKey: String? = null
    private var lastArt: Bitmap? = null
    private var lastAccent: Int? = null

    private val sessionsListener = MediaSessionManager.OnActiveSessionsChangedListener { list -> main.post { setControllers(list ?: emptyList()) } }

    private val mediaCb = object : MediaController.Callback() {
        override fun onPlaybackStateChanged(state: PlaybackState?) { main.post { pushMedia() } }
        override fun onMetadataChanged(metadata: MediaMetadata?) { main.post { pushMedia() } }
        override fun onSessionDestroyed() { main.post { pushMedia() } }
    }

    private val power = object : BroadcastReceiver() {
        override fun onReceive(c: Context, i: Intent) {
            val level = batteryLevel()
            when (i.action) {
                Intent.ACTION_POWER_CONNECTED -> Island.toast(ToastInfo("Charging", "$level%", null, null, 1, level), 3000)
                Intent.ACTION_POWER_DISCONNECTED -> Island.toast(ToastInfo("Unplugged", "$level%", null, null, 0, level), 2500)
                Intent.ACTION_BATTERY_LOW -> Island.toast(ToastInfo("Battery low", "$level%", null, null, 2, level), 4000)
            }
        }
    }

    override fun onCreate() {
        super.onCreate()
        instance = this
    }

    override fun onListenerConnected() {
        Status.listenerConnected = true
        main.post {
            Island.mediaHandler = ::mediaCmd
            Island.openMediaHandler = { runCatching { active?.sessionActivity?.send() } }
            runCatching {
                registerReceiver(power, IntentFilter().apply {
                    addAction(Intent.ACTION_POWER_CONNECTED); addAction(Intent.ACTION_POWER_DISCONNECTED); addAction(Intent.ACTION_BATTERY_LOW)
                })
            }
            msm = getSystemService(MediaSessionManager::class.java)
            try {
                val cn = ComponentName(this, IslandService::class.java)
                msm?.addOnActiveSessionsChangedListener(sessionsListener, cn, main)
                setControllers(msm?.getActiveSessions(cn) ?: emptyList())
            } catch (e: SecurityException) {
                Status.lastError = "Media access denied: ${e.message}"
            }
        }
    }

    override fun onListenerDisconnected() {
        Status.listenerConnected = false
        main.post { teardown() }
    }

    override fun onDestroy() {
        Status.listenerConnected = false
        teardown()
        instance = null
        super.onDestroy()
    }

    private fun teardown() {
        runCatching { unregisterReceiver(power) }
        runCatching { msm?.removeOnActiveSessionsChangedListener(sessionsListener) }
        controllers.forEach { runCatching { it.unregisterCallback(mediaCb) } }
        controllers = emptyList(); active = null
        Island.mediaHandler = null; Island.openMediaHandler = null
        Island.setMedia(null)
        Status.mediaLine = null
    }

    // ---------- media ----------
    private fun setControllers(list: List<MediaController>) {
        controllers.forEach { runCatching { it.unregisterCallback(mediaCb) } }
        controllers = list
        list.forEach { runCatching { it.registerCallback(mediaCb, main) } }
        pushMedia()
    }

    /** Re-sends the current media state to the island (also called when the overlay starts). */
    fun pushMedia() {
        val playing = controllers.firstOrNull { it.playbackState?.state == PlaybackState.STATE_PLAYING }
        val c = playing ?: controllers.firstOrNull {
            it.metadata?.getString(MediaMetadata.METADATA_KEY_TITLE) != null &&
                it.playbackState?.state in listOf(PlaybackState.STATE_PAUSED, PlaybackState.STATE_BUFFERING)
        }
        active = c
        val md = c?.metadata
        val title = md?.getString(MediaMetadata.METADATA_KEY_TITLE) ?: md?.getString(MediaMetadata.METADATA_KEY_DISPLAY_TITLE)
        if (c == null || md == null || title.isNullOrEmpty()) { Island.setMedia(null); Status.mediaLine = null; return }
        val artist = md.getString(MediaMetadata.METADATA_KEY_ARTIST) ?: md.getString(MediaMetadata.METADATA_KEY_DISPLAY_SUBTITLE) ?: ""
        val key = "${c.packageName}|$title|$artist"
        if (key != lastArtKey) {
            lastArtKey = key
            val raw = md.getBitmap(MediaMetadata.METADATA_KEY_ALBUM_ART) ?: md.getBitmap(MediaMetadata.METADATA_KEY_ART) ?: md.getBitmap(MediaMetadata.METADATA_KEY_DISPLAY_ICON)
            lastArt = raw?.let { squareThumb(it, 160) }
            lastAccent = lastArt?.let { accentOf(it) }
        }
        val ps = c.playbackState
        Status.mediaLine = "$title — ${c.packageName}"
        Island.setMedia(MediaInfo(title, artist, lastArt, lastAccent, ps?.state == PlaybackState.STATE_PLAYING, ps?.position?.coerceAtLeast(0) ?: 0, md.getLong(MediaMetadata.METADATA_KEY_DURATION)))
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
        if (w <= 0f) return null
        var cr = r / w / 255f; var cg = g / w / 255f; var cb = bl / w / 255f
        val mx = maxOf(cr, cg, cb); val mn = minOf(cr, cg, cb)
        if (mx < 0.08f || (mx - mn) / mx < 0.18f) return null
        val k = (0.82f / mx).coerceIn(1f, 3f)
        cr = minOf(1f, cr * k); cg = minOf(1f, cg * k); cb = minOf(1f, cb * k)
        return Color.rgb((cr * 255).toInt(), (cg * 255).toInt(), (cb * 255).toInt())
    }

    private fun mediaCmd(cmd: Int) {
        val t = active?.transportControls ?: return
        when (cmd) {
            0 -> t.skipToPrevious()
            1 -> if (active?.playbackState?.state == PlaybackState.STATE_PLAYING) t.pause() else t.play()
            2 -> t.skipToNext()
        }
    }

    // ---------- notifications ----------
    override fun onNotificationPosted(sbn: StatusBarNotification) {
        if (!Island.running) return
        val n = sbn.notification ?: return
        if (sbn.packageName == packageName) return
        // Calls are ongoing/foreground notifications, so test for them before the noise filter.
        val call = n.category == Notification.CATEGORY_CALL
        if (!call && n.flags and (Notification.FLAG_ONGOING_EVENT or Notification.FLAG_GROUP_SUMMARY or Notification.FLAG_FOREGROUND_SERVICE) != 0) return
        // Chat apps re-post the same notification as they update it; don't toast it repeatedly.
        val nowMs = SystemClock.elapsedRealtime()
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
            Island.toast(ToastInfo(title.ifEmpty { label }, body.ifEmpty { label }, icon, n.contentIntent), if (call) 8000 else 4500)
        }
    }

    private fun batteryLevel(): Int = getSystemService(BatteryManager::class.java).getIntProperty(BatteryManager.BATTERY_PROPERTY_CAPACITY)
}
