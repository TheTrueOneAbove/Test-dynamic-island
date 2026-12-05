package com.dynamicisland.companion

import android.app.PendingIntent
import android.content.Context
import android.graphics.*
import android.os.SystemClock
import android.text.Layout
import android.text.StaticLayout
import android.text.TextPaint
import android.text.TextUtils
import android.view.Choreographer
import android.view.MotionEvent
import android.view.View

class MediaInfo(
    val title: String,
    val artist: String,
    val art: Bitmap?,
    val accent: Int?,
    val playing: Boolean,
    val pos: Long,
    val dur: Long,
    val at: Long = SystemClock.elapsedRealtime(),
)

class ToastInfo(
    val title: String,
    val body: String,
    val icon: Bitmap?,
    val tap: PendingIntent?,
    val kind: Int = 0, // 0 notification, 1 charging, 2 battery low / unplugged
    val level: Int = -1,
)

class TimerInfo(val label: String, val totalMs: Long, val endAt: Long = SystemClock.elapsedRealtime() + totalMs)

/** Assistant state shown on the island. */
sealed class AiState {
    object Off : AiState()
    class Typing(val text: String) : AiState()
    object Thinking : AiState()
    class Reply(val text: String, val error: Boolean) : AiState()
}

/** The Apple Intelligence palette, in order. */
object Glow {
    private val pal = intArrayOf(
        Color.rgb(0x8D, 0x9F, 0xFF), Color.rgb(0xBC, 0x82, 0xF3), Color.rgb(0xF5, 0xB9, 0xEA),
        Color.rgb(0xFF, 0x67, 0x78), Color.rgb(0xFF, 0xBA, 0x71), Color.rgb(0xC6, 0x86, 0xFF),
    )

    fun at(u: Float): Int {
        val n = pal.size
        val x = ((u % 1f) + 1f) % 1f * n
        val i = x.toInt() % n
        var f = x - x.toInt()
        f = f * f * (3 - 2 * f)
        val a = pal[i]; val b = pal[(i + 1) % n]
        return Color.rgb(
            (Color.red(a) + (Color.red(b) - Color.red(a)) * f).toInt(),
            (Color.green(a) + (Color.green(b) - Color.green(a)) * f).toInt(),
            (Color.blue(a) + (Color.blue(b) - Color.blue(a)) * f).toInt(),
        )
    }

    /** Colours for a seamless sweep, shifted by [t]. */
    fun sweep(t: Float, n: Int = 7) = IntArray(n) { at(it / (n - 1f) + t) }.also { it[n - 1] = it[0] }
}

/** The island itself: one View, custom Canvas drawing, spring-animated geometry. */
class IslandView(ctx: Context, private val host: Host, private val st: Settings) : View(ctx) {

    interface Host {
        fun mediaCmd(cmd: Int) // 0 prev, 1 play/pause, 2 next
        fun toastTap(pi: PendingIntent?)
        fun applyWindow(wPx: Int, hPx: Int, touchable: Boolean)
        fun openMediaApp()
        fun configChanged() {}
        /** Open the question box (pull-down or tap on a quiet island). */
        fun openAsk() {}
        fun cancelAi() {}
        /** Close the question box (tap on the typing island). */
        fun closeAsk() {}
    }

    private enum class Kind { IDLE, MEDIA_C, MEDIA_X, TOAST, TIMER, TYPE, THINK, REPLY }

    private val density = ctx.resources.displayMetrics.density
    private var u = density * st.scale
    private fun dp(v: Float) = v * u

    /** In-app preview: no real window, draws near the top of this view. */
    var preview = false
    var statusBarH = 0f

    // Cutout geometry (px) supplied by the service.
    var cutoutW = 0f
    var cutoutH = 0f
    var cutoutCy = 0f
    var screenW = ctx.resources.displayMetrics.widthPixels.toFloat()
    private fun scrW() = if (preview) width.toFloat() else screenW

    private var media: MediaInfo? = null
    private var toast: ToastInfo? = null
    private var toastUntil = 0L
    private var expanded = false
    private var expandUntil = 0L
    private var timer: TimerInfo? = null
    private var ai: AiState = AiState.Off
    private var aiUntil = 0L

    private val sw = Spring()
    private val sh = Spring()
    private val sr = Spring()
    /** 0 = plain black idle pill, 1 = theme colours (something is happening). */
    private val act = Spring(0f, Preset(0.45f, 1f))
    /** Apple Intelligence rim + halo. */
    private val aiv = Spring(0f, Preset(0.5f, 1f))
    /** Pull-down drag, in px (rubber-banded). */
    private val pull = Spring(0f, Preset(0.34f, 0.68f))
    private val press = Spring(1f, Presets.PRESS)
    private var ca = 0f
    private var kind = Kind.IDLE
    private var lastFrame = 0L
    private var animating = false
    private var theme = st.effectiveTheme()
    private var notch = st.notch
    private var shift = 0f
    private val t0 = SystemClock.uptimeMillis()

    private val fill = Paint(Paint.ANTI_ALIAS_FLAG)
    private val stroke = Paint(Paint.ANTI_ALIAS_FLAG).apply { style = Paint.Style.STROKE }
    private val p = Paint(Paint.ANTI_ALIAS_FLAG)
    private val tTitle = TextPaint(Paint.ANTI_ALIAS_FLAG).apply { typeface = Typeface.create("sans-serif-medium", Typeface.NORMAL) }
    private val tSub = TextPaint(Paint.ANTI_ALIAS_FLAG).apply { typeface = Typeface.SANS_SERIF }
    private val tSmall = TextPaint(Paint.ANTI_ALIAS_FLAG).apply { typeface = Typeface.SANS_SERIF }
    private val tBody = TextPaint(Paint.ANTI_ALIAS_FLAG).apply { typeface = Typeface.SANS_SERIF }
    private val path = Path()
    private val rect = RectF()
    private val shaderMatrix = Matrix()
    private var replyLayout: StaticLayout? = null

    private val frame = Choreographer.FrameCallback { onFrame(it) }
    private val expire = Runnable { tick() }

    // ---------- public state ----------
    private fun applyScale() {
        u = density * st.scale
        tTitle.textSize = dp(15f); tSub.textSize = dp(12.5f); tSmall.textSize = dp(11f); tBody.textSize = dp(14f)
        stroke.strokeWidth = dp(1f)
    }

    fun applySettings() {
        applyScale()
        theme = st.effectiveTheme()
        notch = st.notch
        relayoutReply()
        retarget()
        invalidate()
    }

    fun setMedia(m: MediaInfo?) {
        media = m
        if (m == null) expanded = false
        retarget()
        invalidate()
    }

    fun setExpanded(b: Boolean) {
        expanded = b && media != null
        expandUntil = SystemClock.uptimeMillis() + 60_000
        retarget(); invalidate()
    }

    fun clearToast() {
        toast = null
        removeCallbacks(expire)
        retarget(); invalidate()
    }

    fun showToast(t: ToastInfo, ms: Long) {
        toast = t
        toastUntil = SystemClock.uptimeMillis() + ms
        removeCallbacks(expire)
        postDelayed(expire, ms)
        retarget()
        invalidate()
    }

    fun setTimer(t: TimerInfo?) {
        timer = t
        retarget(); invalidate()
    }

    fun setAi(s: AiState, ms: Long = 0) {
        ai = s
        aiUntil = if (ms > 0) SystemClock.uptimeMillis() + ms else 0
        if (ms > 0) { removeCallbacks(expire); postDelayed(expire, ms) }
        relayoutReply()
        retarget(); invalidate()
    }

    val aiState get() = ai

    /** Re-derive sizes after the cut-out is known, and force the host to receive them. */
    fun refreshGeometry() {
        lastWin = floatArrayOf(-1f, -1f)
        retarget()
    }

    override fun onAttachedToWindow() {
        super.onAttachedToWindow()
        refreshGeometry()
    }

    private fun tick() {
        val now = SystemClock.uptimeMillis()
        if (toast != null && now >= toastUntil) toast = null
        if (expanded && now >= expandUntil) expanded = false
        if (aiUntil in 1..now) { ai = AiState.Off; aiUntil = 0 }
        retarget()
        invalidate()
    }

    private fun idleH() = if (cutoutH > 0) cutoutH + dp(if (notch) 0f else 6f) else dp(if (notch) 30f else 28f)
    private fun idleW() = if (cutoutW > 0) maxOf(cutoutW + dp(if (notch) 14f else 18f), idleH() * 2.3f) else dp(if (notch) 150f else 100f)
    /** Expanded content starts below the camera when there is one. */
    private fun top0() = if (cutoutH > 0) idleH() - dp(4f) else 0f
    private fun topY(): Float = when {
        preview -> dp(16f)
        notch -> 0f
        cutoutH > 0 -> maxOf(dp(3f), cutoutCy - idleH() / 2f) + dp(st.offsetY.toFloat())
        statusBarH > 0 -> maxOf(dp(3f), (statusBarH - idleH()) / 2f) + dp(st.offsetY.toFloat())
        else -> dp(8f) + dp(st.offsetY.toFloat())
    }

    private fun kindNow(): Kind = when {
        ai is AiState.Typing -> Kind.TYPE
        ai is AiState.Thinking -> Kind.THINK
        ai is AiState.Reply -> Kind.REPLY
        toast != null -> Kind.TOAST
        media != null && expanded -> Kind.MEDIA_X
        timer != null -> Kind.TIMER
        media != null -> Kind.MEDIA_C
        else -> Kind.IDLE
    }

    private fun relayoutReply() {
        val r = ai as? AiState.Reply ?: run { replyLayout = null; return }
        val w = (minOf(dp(360f), scrW() - dp(24f)) - dp(40f)).toInt().coerceAtLeast(10)
        replyLayout = StaticLayout.Builder.obtain(r.text, 0, r.text.length, tBody, w)
            .setAlignment(Layout.Alignment.ALIGN_NORMAL).setLineSpacing(0f, 1.12f).setMaxLines(9)
            .setEllipsize(TextUtils.TruncateAt.END).build()
    }

    private fun targetFor(k: Kind): FloatArray {
        val maxW = scrW() - dp(24f)
        val ch = maxOf(idleH(), dp(36f))
        return when (k) {
            Kind.IDLE -> if (st.idleVisible) floatArrayOf(idleW(), idleH(), idleH() / 2f) else floatArrayOf(0f, 0f, 0f)
            Kind.MEDIA_C -> floatArrayOf(minOf(maxOf(idleW() + dp(110f), dp(230f)), maxW), ch, ch / 2f)
            Kind.TIMER -> floatArrayOf(minOf(maxOf(idleW() + dp(120f), dp(220f)), maxW), ch, ch / 2f)
            Kind.MEDIA_X -> floatArrayOf(minOf(dp(350f), maxW), dp(138f), dp(34f))
            Kind.TOAST -> floatArrayOf(minOf(dp(340f), maxW), dp(68f), dp(32f))
            Kind.TYPE -> floatArrayOf(minOf(dp(360f), maxW), top0() + dp(54f), dp(27f))
            Kind.THINK -> floatArrayOf(minOf(dp(232f), maxW), top0() + dp(54f), dp(27f))
            Kind.REPLY -> {
                val th = replyLayout?.height?.toFloat() ?: dp(20f)
                floatArrayOf(minOf(dp(360f), maxW), (top0() + th + dp(62f)).coerceIn(dp(90f), dp(300f)), dp(30f))
            }
        }
    }

    private fun live() = when (kind) {
        Kind.TYPE, Kind.THINK, Kind.TIMER -> true
        Kind.MEDIA_C, Kind.MEDIA_X -> media?.playing == true
        else -> false
    }

    private fun touchable() = kind != Kind.IDLE || (st.pullDown && st.featAssistant && st.idleVisible)

    private fun retarget() {
        val k = kindNow()
        val t = targetFor(k)
        val (ow, oh) = sw.target to sh.target
        val pre = when {
            st.reduceMotion -> Presets.CALM
            t[0] * t[1] > ow * oh + 1f -> Presets.EXPAND
            t[0] * t[1] < ow * oh - 1f -> Presets.COLLAPSE
            else -> Presets.SWAP
        }
        if (k != kind) {
            kind = k
            ca = 0f
        }
        if (t[0] != sw.target || t[1] != sh.target || t[2] != sr.target) {
            sw.set(t[0], pre); sh.set(t[1], pre); sr.set(t[2], pre)
        }
        act.target = if (k == Kind.IDLE) 0f else 1f
        aiv.target = when (k) { Kind.THINK -> 1f; Kind.TYPE -> 0.55f; else -> 0f }
        // Window must be large enough for the animation, never larger than needed once settled.
        pushWindow(maxOf(sw.x, t[0]) + pullW(), maxOf(sh.x, t[1]) + pullH(), touchable())
        kick()
    }

    private fun kick() {
        if (!animating) {
            animating = true
            lastFrame = 0
            Choreographer.getInstance().postFrameCallback(frame)
        }
    }

    private var lastWin = floatArrayOf(-1f, -1f)
    private var lastTouch = false
    private fun pushWindow(w: Float, h: Float, touchable: Boolean) {
        val ww = w + dp(24f)
        val hh = topY() + h + dp(6f)
        if (preview) return
        if (Math.abs(ww - lastWin[0]) > 1f || Math.abs(hh - lastWin[1]) > 1f || touchable != lastTouch) {
            lastWin = floatArrayOf(ww, hh)
            lastTouch = touchable
            host.applyWindow(Math.ceil(ww.toDouble()).toInt(), Math.ceil(hh.toDouble()).toInt(), touchable)
        }
    }

    private fun onFrame(nanos: Long) {
        val dt = if (lastFrame == 0L) 1f / 60f else ((nanos - lastFrame) / 1e9f).coerceIn(0f, 0.05f)
        lastFrame = nanos
        for (s in arrayOf(sw, sh, sr, act, aiv, pull, press)) s.step(dt)
        ca = minOf(1f, ca + dt * 5.5f)
        val eps = 0.4f
        val done = sw.settled(eps) && sh.settled(eps) && sr.settled(eps) && act.settled(0.003f) && aiv.settled(0.003f) &&
            pull.settled(0.4f) && press.settled(0.002f) && dragY < 0f && ca >= 1f
        if (done) {
            for (s in arrayOf(sw, sh, sr, act, aiv, pull, press)) s.finish()
            val t = targetFor(kind)
            pushWindow(t[0], t[1], touchable())
        }
        invalidate()
        if (done && !live()) {
            animating = false
        } else if (done) {
            // Continuous content (orb, caret, timer, equaliser): keep frames coming, gently.
            animating = false
            postOnAnimationDelayed({ kick() }, if (kind == Kind.MEDIA_C || kind == Kind.MEDIA_X || kind == Kind.TIMER) 50 else 0)
        } else {
            Choreographer.getInstance().postFrameCallback(frame)
        }
    }

    // ---------- drawing ----------
    private fun withAlpha(c: Int, a: Float) = Color.argb((Color.alpha(c) * a.coerceIn(0f, 1f)).toInt(), Color.red(c), Color.green(c), Color.blue(c))

    private fun pullW() = pull.x.coerceAtLeast(0f) * 2.4f
    private fun pullH() = pull.x.coerceAtLeast(0f) * 0.62f

    override fun onDraw(c: Canvas) {
        val pr = press.x
        val w = (sw.x + pullW()) * pr
        val h = (sh.x + pullH()) * (1f - (1f - pr) * 0.6f)
        if (w < 2f || h < 2f) return
        val t = (SystemClock.uptimeMillis() - t0) / 1000f
        val ix = (width - w) / 2f + shift
        val iy = topY()
        val rad = sr.x.coerceAtMost(minOf(w, h) / 2f)
        val oled = st.oled
        val a = ca * ca
        val mediaAccent = if (st.dynamicAccent && !oled) media?.accent else null
        val accent = mediaAccent ?: theme.accent
        val accent2 = if (mediaAccent != null) blend(mediaAccent, theme.accent2, 0.5f) else theme.accent2
        val txt = if (oled) Color.rgb(210, 210, 210) else Color.rgb(247, 247, 247)
        val sub = if (oled) Color.rgb(133, 133, 133) else Color.rgb(173, 173, 173)
        val k = act.x.coerceIn(0f, 1f)
        val top = blend(Color.BLACK, theme.top, k)
        val bot = blend(Color.BLACK, theme.bot, k)
        val ai = aiv.x.coerceIn(0f, 1f)

        // Siri-style halo: soft colour blooms drifting beneath the island.
        if (ai > 0.004f && !oled) {
            for (i in 0 until 4) {
                val col = Glow.at(i / 4f + t * 0.06f)
                val ox = Math.sin((t * 0.8f + i * 1.7f).toDouble()).toFloat() * w * 0.16f
                val gx = ix + w / 2f + ox; val gy = iy + h * 0.62f
                val gr = maxOf(w * 0.3f, dp(40f))
                p.shader = RadialGradient(gx, gy, gr, withAlpha(col, 0.24f * ai), withAlpha(col, 0f), Shader.TileMode.CLAMP)
                c.drawCircle(gx, gy, gr, p)
            }
            p.shader = null
        }

        // silhouette, in the chosen material
        buildShape(ix, iy, w, h, rad)
        when {
            oled -> { fill.shader = null; fill.color = Color.BLACK; c.drawPath(path, fill) }
            st.material == "glass" -> {
                fill.shader = LinearGradient(0f, iy, 0f, iy + h, withAlpha(top, 0.62f), withAlpha(bot, 0.78f), Shader.TileMode.CLAMP)
                c.drawPath(path, fill)
                fill.shader = LinearGradient(0f, iy, 0f, iy + h * 0.6f, intArrayOf(Color.argb(40, 255, 255, 255), Color.argb(10, 255, 255, 255), 0), floatArrayOf(0f, 0.6f, 1f), Shader.TileMode.CLAMP)
                c.drawPath(path, fill)
                stroke.shader = LinearGradient(0f, iy, 0f, iy + h, intArrayOf(Color.argb(140, 255, 255, 255), Color.argb(36, 255, 255, 255), Color.argb(70, 255, 255, 255)), null, Shader.TileMode.CLAMP)
                c.drawPath(path, stroke); stroke.shader = null
            }
            st.material == "liquid" -> {
                fill.shader = LinearGradient(0f, iy, 0f, iy + h, withAlpha(top, 0.30f + 0.25f * k), withAlpha(bot, 0.40f + 0.25f * k), Shader.TileMode.CLAMP)
                c.drawPath(path, fill)
                fill.shader = LinearGradient(0f, iy, 0f, iy + h, intArrayOf(Color.argb(44, 255, 255, 255), Color.argb(8, 255, 255, 255), 0, 0, Color.argb(20, 255, 255, 255)), floatArrayOf(0f, 0.18f, 0.5f, 0.9f, 1f), Shader.TileMode.CLAMP)
                c.drawPath(path, fill)
                stroke.shader = LinearGradient(0f, iy, 0f, iy + h, intArrayOf(Color.argb(215, 255, 255, 255), Color.argb(40, 255, 255, 255), Color.argb(20, 255, 255, 255), Color.argb(128, 255, 255, 255)), floatArrayOf(0f, 0.3f, 0.7f, 1f), Shader.TileMode.CLAMP)
                c.drawPath(path, stroke); stroke.shader = null
            }
            else -> {
                fill.shader = if (top == bot) null else LinearGradient(0f, iy, 0f, iy + h, top, bot, Shader.TileMode.CLAMP)
                fill.color = top
                c.drawPath(path, fill)
                if (!notch && k > 0.01f) { stroke.color = withAlpha(accent, 0.22f * k); c.drawPath(path, stroke) }
            }
        }
        fill.shader = null

        c.save()
        c.clipPath(path)
        when (kind) {
            Kind.IDLE -> {}
            Kind.MEDIA_C -> drawCompact(c, ix, iy, w, h, accent, accent2, txt, a)
            Kind.MEDIA_X -> drawExpanded(c, ix, iy, w, h, accent, accent2, txt, sub, a)
            Kind.TOAST -> drawToast(c, ix, iy, w, h, accent, accent2, txt, sub, a)
            Kind.TIMER -> drawTimer(c, ix, iy, w, h, txt, a)
            Kind.TYPE -> drawType(c, ix, iy + top0(), w, h - top0(), txt, sub, a, t)
            Kind.THINK -> drawThink(c, ix, iy + top0(), w, h - top0(), txt, a, t)
            Kind.REPLY -> drawReply(c, ix, iy + top0(), w, h - top0(), accent, txt, a)
        }
        // Pull-down hint.
        val pl = pull.x
        if (pl > dp(6f) && kind != Kind.TYPE) {
            val kk = ((pl - dp(6f)) / dp(34f)).coerceIn(0f, 1f)
            val ready = pl >= PULL_OPEN * u
            val label = if (ready) "Release to ask" else "Pull to ask"
            val lw = tTitle.measureText(label)
            val orb = dp(8f + 3f * kk)
            val total = orb * 2.6f + dp(10f) + lw
            val x0 = ix + (w - total) / 2f
            val cy = iy + h - dp(22f) * (0.6f + 0.4f * kk)
            drawOrb(c, x0 + orb * 1.3f, cy, orb, t, ready, 0f, kk)
            text(c, label, tTitle, x0 + orb * 2.6f + dp(10f), cy + dp(5f), lw + dp(4f), txt, kk * if (ready) 1f else 0.75f)
        }
        c.restore()

        // Apple Intelligence rim: the palette sweeping around the edge.
        if (ai > 0.004f) {
            val sg = SweepGradient(ix + w / 2f, iy + h / 2f, Glow.sweep(t * 0.07f), null)
            shaderMatrix.reset(); shaderMatrix.setRotate(t * 80f, ix + w / 2f, iy + h / 2f)
            sg.setLocalMatrix(shaderMatrix)
            stroke.shader = sg
            stroke.strokeWidth = dp(1.8f + 0.6f * Math.abs(Math.sin(t * 2.0)).toFloat())
            stroke.alpha = (255 * ai * if (oled) 0.7f else 1f).toInt()
            c.drawPath(path, stroke)
            stroke.shader = null; stroke.alpha = 255; stroke.strokeWidth = dp(1f)
        }
    }

    /**
     * Face ID-style orb: points on a sphere turning in 3D (perspective, depth-shaded size and
     * opacity) wrapped by a tilted ring of ticks spinning the other way.
     */
    private fun drawOrb(c: Canvas, cx: Float, cy: Float, rad: Float, t0: Float, fast: Boolean, energy: Float, alpha: Float) {
        val t = if (st.reduceMotion) t0 * 0.25f else t0
        val yaw = t * if (fast) 2.4f else 1.5f
        val pitch = 0.45f + 0.18f * Math.sin(t * 0.7).toFloat()
        val sy = Math.sin(yaw.toDouble()).toFloat(); val cyw = Math.cos(yaw.toDouble()).toFloat()
        val sp = Math.sin(pitch.toDouble()).toFloat(); val cp = Math.cos(pitch.toDouble()).toFloat()
        val out = FloatArray(3)
        fun proj(x: Float, y: Float, z: Float) {
            val x1 = x * cyw + z * sy; val z1 = -x * sy + z * cyw
            val y2 = y * cp - z1 * sp; val z2 = y * sp + z1 * cp
            val s = 3f / (3f - z2)
            out[0] = cx + x1 * rad * s; out[1] = cy + y2 * rad * s; out[2] = z2
        }
        val core = Glow.at(t * 0.05f)
        p.shader = RadialGradient(cx, cy, rad * 1.3f, withAlpha(core, 0.32f * alpha), withAlpha(core, 0f), Shader.TileMode.CLAMP)
        c.drawCircle(cx, cy, rad * 1.3f, p); p.shader = null
        // (z, kind, x0, y0, x1, y1, u)
        val items = ArrayList<FloatArray>(96)
        val n = 58
        for (i in 0 until n) {
            val y = 1f - 2f * (i + 0.5f) / n
            val rr = Math.sqrt(maxOf(0f, 1f - y * y).toDouble()).toFloat()
            val phi = i * 2.399963f
            val rip = 1f + energy * 0.13f * Math.sin((phi * 3f + t * 6f).toDouble()).toFloat() * Math.cos((y * 4f - t * 3f).toDouble()).toFloat()
            proj(Math.cos(phi.toDouble()).toFloat() * rr * rip, y * rip, Math.sin(phi.toDouble()).toFloat() * rr * rip)
            items.add(floatArrayOf(out[2], 0f, out[0], out[1], 0f, 0f, i / n.toFloat() * 0.5f + y * 0.25f))
        }
        val st1 = Math.sin(1.05).toFloat(); val ct1 = Math.cos(1.05).toFloat()
        val sz = Math.sin(0.35).toFloat(); val cz = Math.cos(0.35).toFloat()
        val m = 28
        for (kk in 0 until m) {
            val ang = kk / m.toFloat() * 6.2831855f - t * if (fast) 2f else 1.1f
            fun ring(r: Float) {
                var x = Math.cos(ang.toDouble()).toFloat() * r; var y = 0f; var z = Math.sin(ang.toDouble()).toFloat() * r
                val y1 = y * ct1 - z * st1; val z1 = y * st1 + z * ct1; y = y1; z = z1
                val x2 = x * cz - y * sz; val y2 = x * sz + y * cz; x = x2; y = y2
                proj(x, y, z)
            }
            ring(1.30f); val ax = out[0]; val ay = out[1]; val az = out[2]
            ring(1.48f)
            items.add(floatArrayOf(az, 1f, ax, ay, out[0], out[1], kk / m.toFloat()))
        }
        items.sortBy { it[0] }
        val sc = rad / dp(13f)
        for (it in items) {
            if (it[1] == 0f) {
                val d = (it[0] + 1f) * 0.5f
                fill.color = withAlpha(blend(Glow.at(it[6] + t * 0.06f), Color.WHITE, 0.25f * d), (0.15f + 0.85f * Math.pow(d.toDouble(), 1.6).toFloat()) * alpha)
                c.drawCircle(it[2], it[3], dp(0.6f + 1.1f * d) * sc, fill)
            } else {
                val d = ((it[0] + 1.3f) / 2.6f).coerceIn(0f, 1f)
                stroke.color = withAlpha(Glow.at(it[6] - t * 0.08f), (0.12f + 0.75f * d) * alpha)
                stroke.strokeWidth = dp(0.8f + 0.8f * d) * sc
                stroke.strokeCap = Paint.Cap.ROUND
                c.drawLine(it[2], it[3], it[4], it[5], stroke)
            }
        }
        stroke.strokeWidth = dp(1f); stroke.strokeCap = Paint.Cap.BUTT
    }

    private fun drawThink(c: Canvas, ix: Float, iy: Float, w: Float, h: Float, txt: Int, a: Float, t: Float) {
        val cy = iy + h / 2f
        drawOrb(c, ix + dp(32f), cy, dp(13f), t, false, 0f, a)
        val label = "Thinking"
        val x = ix + dp(60f)
        // iOS-style shimmer: dim label with a bright band sweeping across it.
        text(c, label, tTitle, x, cy + dp(5.5f), w - dp(78f), txt, 0.55f * a)
        val lw = tTitle.measureText(label)
        val sx = x + ((t * 0.55f) % 1f * 1.6f - 0.3f) * lw
        for ((dx, al) in listOf(-22f to 0.25f, -12f to 0.6f, 0f to 1f)) {
            c.save()
            c.clipRect(sx + dp(dx), cy - dp(12f), sx + dp(dx) + dp(44f - 2f * Math.abs(dx)), cy + dp(12f))
            text(c, label, tTitle, x, cy + dp(5.5f), w - dp(78f), txt, al * a)
            c.restore()
        }
    }

    private fun drawType(c: Canvas, ix: Float, iy: Float, w: Float, h: Float, txt: Int, sub: Int, a: Float, t: Float) {
        val cy = iy + h / 2f
        drawOrb(c, ix + dp(28f), cy, dp(9f), t * 0.45f, false, 0f, a)
        val s = (ai as? AiState.Typing)?.text ?: ""
        val x0 = ix + dp(50f); val x1 = ix + w - dp(22f)
        val avail = x1 - x0
        val caretA = (0.5f + 0.5f * Math.cos(t * 6.2831855 * 0.9).toFloat()) * a
        fill.color = withAlpha(Glow.at(t * 0.08f), caretA)
        if (s.isEmpty()) {
            text(c, "Ask ${Ai.NAME}…", tTitle, x0, cy + dp(5.5f), avail, sub, a)
            rect.set(x0 - dp(1f), cy - dp(9f), x0 + dp(1f), cy + dp(9f)); c.drawRoundRect(rect, dp(1f), dp(1f), fill)
        } else {
            val tw = tTitle.measureText(s)
            val off = maxOf(0f, tw - avail + dp(4f))
            c.save(); c.clipRect(x0, iy, x1, iy + h)
            tTitle.color = withAlpha(txt, a); c.drawText(s, x0 - off, cy + dp(5.5f), tTitle)
            c.restore()
            val cx = minOf(x0 + tw - off, x1)
            rect.set(cx + dp(1f), cy - dp(9f), cx + dp(3f), cy + dp(9f)); c.drawRoundRect(rect, dp(1f), dp(1f), fill)
        }
    }

    private fun drawReply(c: Canvas, ix: Float, iy: Float, w: Float, h: Float, accent: Int, txt: Int, a: Float) {
        val r = ai as? AiState.Reply ?: return
        val oc = if (r.error) Color.rgb(255, 122, 112) else accent
        fill.color = withAlpha(oc, 0.30f * a); c.drawCircle(ix + dp(28f), iy + dp(26f), dp(9f), fill)
        fill.color = withAlpha(oc, a); c.drawCircle(ix + dp(28f), iy + dp(26f), dp(5.5f), fill)
        text(c, Ai.NAME, tSmall, ix + dp(44f), iy + dp(30f), w - dp(70f), oc, a)
        val l = replyLayout ?: return
        c.save(); c.translate(ix + dp(20f), iy + dp(46f))
        tBody.color = withAlpha(txt, a)
        l.draw(c)
        c.restore()
    }

    private fun drawTimer(c: Canvas, ix: Float, iy: Float, w: Float, h: Float, txt: Int, a: Float) {
        val tm = timer ?: return
        val orange = Color.rgb(255, 158, 10)
        val left = (tm.endAt - SystemClock.elapsedRealtime()).coerceAtLeast(0)
        val cy = iy + h / 2f
        val cx = ix + dp(20f); val rr = dp(9f)
        stroke.color = withAlpha(orange, 0.25f * a); stroke.strokeWidth = dp(3f)
        c.drawCircle(cx, cy, rr, stroke)
        stroke.color = withAlpha(orange, a); stroke.strokeCap = Paint.Cap.ROUND
        rect.set(cx - rr, cy - rr, cx + rr, cy + rr)
        c.drawArc(rect, -90f, 360f * (left.toFloat() / tm.totalMs.coerceAtLeast(1)), false, stroke)
        stroke.strokeWidth = dp(1f); stroke.strokeCap = Paint.Cap.BUTT
        val s = (left + 999) / 1000
        val time = if (s >= 3600) "%d:%02d:%02d".format(s / 3600, s / 60 % 60, s % 60) else "%d:%02d".format(s / 60, s % 60)
        val tw = tTitle.measureText(time)
        tTitle.color = withAlpha(orange, a); c.drawText(time, ix + w - dp(16f) - tw, cy + dp(5.5f), tTitle)
        if (cutoutW <= 0f) text(c, tm.label, tSub, ix + dp(38f), cy + dp(4.5f), w - tw - dp(70f), txt, 0.9f * a)
    }

    private fun buildShape(x: Float, y: Float, w: Float, h: Float, r0: Float) {
        path.reset()
        val r = r0.coerceAtMost(h / 2f).coerceAtMost(w / 2f)
        val x1 = x + w
        val y1 = y + h
        if (notch) {
            val f = dp(10f).coerceAtMost(h / 2f)
            path.moveTo(x - f, y)
            path.lineTo(x1 + f, y)
            path.arcTo(x1 - f, y, x1 + f, y + 2 * f, -90f, -90f, false)   // concave fillet
            path.lineTo(x1, y1 - r)
            path.arcTo(x1 - 2 * r, y1 - 2 * r, x1, y1, 0f, 90f, false)
            path.lineTo(x + r, y1)
            path.arcTo(x, y1 - 2 * r, x + 2 * r, y1, 90f, 90f, false)
            path.lineTo(x, y + f)
            path.arcTo(x - f, y, x + f, y + 2 * f, 0f, -90f, false)
            path.close()
        } else {
            rect.set(x, y, x1, y1)
            path.addRoundRect(rect, r, r, Path.Direction.CW)
        }
    }

    private fun blend(a: Int, b: Int, t: Float) = Color.rgb(
        (Color.red(a) + (Color.red(b) - Color.red(a)) * t).toInt(),
        (Color.green(a) + (Color.green(b) - Color.green(a)) * t).toInt(),
        (Color.blue(a) + (Color.blue(b) - Color.blue(a)) * t).toInt(),
    )

    private fun text(c: Canvas, s: String, paint: Paint, x: Float, baseline: Float, maxW: Float, color: Int, a: Float) {
        paint.color = withAlpha(color, a)
        val cs = TextUtils.ellipsize(s, android.text.TextPaint(paint), maxW, TextUtils.TruncateAt.END)
        c.drawText(cs, 0, cs.length, x, baseline, paint)
    }

    private fun drawArt(c: Canvas, m: MediaInfo, x: Float, y: Float, s: Float, r: Float, accent: Int, accent2: Int, a: Float) {
        val bmp = m.art
        if (bmp != null) {
            val sh = BitmapShader(bmp, Shader.TileMode.CLAMP, Shader.TileMode.CLAMP)
            shaderMatrix.reset()
            shaderMatrix.setScale(s / bmp.width, s / bmp.height)
            shaderMatrix.postTranslate(x, y)
            sh.setLocalMatrix(shaderMatrix)
            p.shader = sh
            p.alpha = (255 * a).toInt()
            rect.set(x, y, x + s, y + s)
            c.drawRoundRect(rect, r, r, p)
            p.shader = null
            p.alpha = 255
        } else {
            fill.color = withAlpha(blend(accent, accent2, 0.5f), 0.9f * a)
            rect.set(x, y, x + s, y + s)
            c.drawRoundRect(rect, r, r, fill)
            // little note glyph
            fill.color = withAlpha(Color.rgb(12, 12, 14), a)
            c.drawCircle(x + s * 0.42f, y + s * 0.68f, s * 0.12f, fill)
            rect.set(x + s * 0.5f, y + s * 0.25f, x + s * 0.57f, y + s * 0.68f)
            c.drawRect(rect, fill)
        }
    }

    private fun drawCompact(c: Canvas, ix: Float, iy: Float, w: Float, h: Float, accent: Int, accent2: Int, txt: Int, a: Float) {
        val m = media ?: return
        val t = SystemClock.uptimeMillis() / 1000f
        val s = h - dp(10f)
        drawArt(c, m, ix + dp(7f), iy + (h - s) / 2f, s, dp(7f), accent, accent2, a)
        val tw = w - s - dp(14f) - dp(44f)
        text(c, m.title, tSub, ix + dp(7f) + s + dp(8f), iy + h / 2f + dp(4.5f), tw, txt, a)
        // equaliser bars
        val bx = ix + w - dp(32f)
        for (i in 0 until 4) {
            val hh = if (m.playing) dp(4f) + dp(12f) * (((Math.sin((t * (3.1f + i * 0.9f) + i * 1.7f).toDouble()) * 0.5 + 0.5) * (0.6 + 0.4 * Math.abs(Math.sin((t * 1.3f + i).toDouble())))).toFloat()) else dp(4f)
            fill.color = withAlpha(if (i % 2 == 0) accent else accent2, a)
            rect.set(bx + i * dp(6f), iy + h / 2f - hh / 2f, bx + i * dp(6f) + dp(3f), iy + h / 2f + hh / 2f)
            c.drawRoundRect(rect, dp(1.5f), dp(1.5f), fill)
        }
    }

    private fun ctrlRects(ix: Float, iy: Float, w: Float, h: Float): Array<RectF> {
        val x0 = ix + dp(96f)
        val x1 = ix + w - dp(16f)
        val cx = (x0 + x1) / 2f
        val cy = iy + h - dp(26f)
        val s = dp(40f)
        return Array(3) { i -> val ox = (i - 1) * dp(52f); RectF(cx + ox - s / 2, cy - s / 2, cx + ox + s / 2, cy + s / 2) }
    }

    private fun drawExpanded(c: Canvas, ix: Float, iy: Float, w: Float, h: Float, accent: Int, accent2: Int, txt: Int, sub: Int, a: Float) {
        val m = media ?: return
        val t = SystemClock.uptimeMillis() / 1000f
        if (!st.oled) {
            val gx = ix + dp(49f); val gy = iy + dp(49f)
            p.shader = RadialGradient(gx, gy, dp(95f), withAlpha(accent, 0.30f * a), withAlpha(accent, 0f), Shader.TileMode.CLAMP)
            c.drawCircle(gx, gy, dp(95f), p)
            p.shader = null
        }
        drawArt(c, m, ix + dp(14f), iy + dp(14f), dp(70f), dp(14f), accent, accent2, a)
        val tx = ix + dp(96f)
        val tw = w - dp(96f) - dp(34f)
        text(c, m.title, tTitle, tx, iy + dp(30f), tw, txt, a)
        text(c, if (m.artist.isEmpty()) "Playing" else m.artist, tSub, tx, iy + dp(49f), tw, sub, a)
        if (m.playing) for (i in 0 until 3) {
            val hh = dp(3f) + dp(9f) * ((Math.sin((t * (3f + i) + i * 2f).toDouble()) * 0.5 + 0.5).toFloat())
            fill.color = withAlpha(accent, a)
            rect.set(ix + w - dp(28f) + i * dp(5f), iy + dp(22f) - hh, ix + w - dp(28f) + i * dp(5f) + dp(2.5f), iy + dp(22f))
            c.drawRoundRect(rect, dp(1.2f), dp(1.2f), fill)
        }
        // progress
        val pos = if (m.playing) m.pos + (SystemClock.elapsedRealtime() - m.at) else m.pos
        val px0 = tx
        val px1 = ix + w - dp(16f)
        val py = iy + dp(64f)
        fill.color = withAlpha(Color.WHITE, 0.16f * a)
        rect.set(px0, py, px1, py + dp(4f)); c.drawRoundRect(rect, dp(2f), dp(2f), fill)
        if (m.dur > 0) {
            val f = (pos.toFloat() / m.dur).coerceIn(0f, 1f)
            fill.color = withAlpha(accent, a)
            rect.set(px0, py, px0 + maxOf(dp(4f), (px1 - px0) * f), py + dp(4f)); c.drawRoundRect(rect, dp(2f), dp(2f), fill)
            text(c, fmt(pos), tSmall, px0, py + dp(17f), dp(50f), sub, a)
            val r = "-" + fmt(m.dur - pos)
            tSmall.color = withAlpha(sub, a)
            c.drawText(r, px1 - tSmall.measureText(r), py + dp(17f), tSmall)
        }
        // controls
        val rc = ctrlRects(ix, iy, w, h)
        for ((i, r) in rc.withIndex()) {
            val cx = r.centerX(); val cy = r.centerY(); val u = dp(7f)
            if (i == 1) {
                fill.color = withAlpha(Color.WHITE, 0.93f * a)
                c.drawCircle(cx, cy, dp(19f), fill)
                fill.color = withAlpha(Color.rgb(10, 10, 12), a)
                if (m.playing) {
                    rect.set(cx - u * 0.75f, cy - u, cx - u * 0.2f, cy + u); c.drawRoundRect(rect, 2f, 2f, fill)
                    rect.set(cx + u * 0.2f, cy - u, cx + u * 0.75f, cy + u); c.drawRoundRect(rect, 2f, 2f, fill)
                } else {
                    path.reset(); path.moveTo(cx - u * 0.6f, cy - u); path.lineTo(cx + u, cy); path.lineTo(cx - u * 0.6f, cy + u); path.close()
                    c.drawPath(path, fill)
                }
            } else {
                fill.color = withAlpha(txt, a)
                val dir = if (i == 0) -1f else 1f
                path.reset()
                path.moveTo(cx - dir * u * 0.9f, cy); path.lineTo(cx + dir * u * 0.1f, cy - u * 0.9f); path.lineTo(cx + dir * u * 0.1f, cy + u * 0.9f); path.close()
                c.drawPath(path, fill)
                rect.set(cx + dir * u * 0.45f - dp(1.2f), cy - u * 0.9f, cx + dir * u * 0.45f + dp(1.2f), cy + u * 0.9f)
                c.drawRect(rect, fill)
            }
        }
    }

    private fun fmt(ms: Long): String {
        val s = (ms.coerceAtLeast(0) / 1000)
        return "${s / 60}:${(s % 60).toString().padStart(2, '0')}"
    }

    private fun drawToast(c: Canvas, ix: Float, iy: Float, w: Float, h: Float, accent: Int, accent2: Int, txt: Int, sub: Int, a: Float) {
        val t = toast ?: return
        val cy = iy + h / 2f
        val s = dp(38f)
        if (t.kind == 0 && t.icon != null) {
            val sh = BitmapShader(t.icon, Shader.TileMode.CLAMP, Shader.TileMode.CLAMP)
            shaderMatrix.reset(); shaderMatrix.setScale(s / t.icon.width, s / t.icon.height); shaderMatrix.postTranslate(ix + dp(14f), cy - s / 2)
            sh.setLocalMatrix(shaderMatrix)
            p.shader = sh; p.alpha = (255 * a).toInt()
            rect.set(ix + dp(14f), cy - s / 2, ix + dp(14f) + s, cy + s / 2)
            c.drawRoundRect(rect, dp(10f), dp(10f), p)
            p.shader = null; p.alpha = 255
        } else {
            val col = when (t.kind) { 1 -> Color.rgb(90, 230, 130); 2 -> Color.rgb(255, 90, 90); else -> accent }
            fill.color = withAlpha(col, 0.28f * a); c.drawCircle(ix + dp(33f), cy, dp(14f), fill)
            fill.color = withAlpha(col, a); c.drawCircle(ix + dp(33f), cy, dp(8f), fill)
        }
        val tx = ix + dp(14f) + s + dp(12f)
        val tw = w - (tx - ix) - dp(14f)
        text(c, t.title, tTitle, tx, cy - dp(3f), tw, txt, a)
        text(c, t.body, tSub, tx, cy + dp(16f), tw, sub, a)
    }

    // ---------- touch ----------
    private var dragY = -1f

    private fun canPull() = st.pullDown && st.featAssistant && (kind == Kind.IDLE || kind == Kind.MEDIA_C || kind == Kind.TIMER)

    override fun onTouchEvent(e: MotionEvent): Boolean {
        val maxPull = PULL_MAX * u
        when (e.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                dragY = e.y
                if (kind != Kind.MEDIA_X && !st.reduceMotion) press.target = 0.965f
                if (canPull()) pushWindow(sw.x + maxPull * 2.4f, sh.x + maxPull * 0.62f, true)
                kick()
                return true
            }
            MotionEvent.ACTION_MOVE -> {
                if (dragY >= 0f && canPull()) {
                    val dy = (e.y - dragY).coerceAtLeast(0f)
                    pull.snap(maxPull * (1f - Math.exp((-dy / maxPull).toDouble()).toFloat()))
                    if (dy > dp(4f)) press.target = 1f
                    kick()
                }
                return true
            }
            MotionEvent.ACTION_CANCEL -> {
                dragY = -1f; press.target = 1f; pull.target = 0f; kick()
                return true
            }
            MotionEvent.ACTION_UP -> {}
            else -> return false
        }
        press.target = 1f
        dragY = -1f
        val pulled = pull.x
        if (pulled >= PULL_OPEN * u && canPull()) {
            // Hand the stretched shape over to the typing state without a jump.
            sw.x += pullW(); sh.x += pullH()
            pull.snap(0f)
            host.openAsk()
            kick()
            return true
        }
        pull.target = 0f
        kick()
        if (pulled > dp(4f)) return true
        val w = sw.x; val h = sh.x
        val ix = (width - w) / 2f; val iy = topY()
        when (kind) {
            Kind.TOAST -> { host.toastTap(toast?.tap); toast = null; retarget() }
            Kind.MEDIA_C -> { expanded = true; expandUntil = SystemClock.uptimeMillis() + 6000; removeCallbacks(expire); postDelayed(expire, 6000); retarget() }
            Kind.MEDIA_X -> {
                val rc = ctrlRects(ix, iy, w, h)
                val hit = rc.indexOfFirst { it.contains(e.x, e.y) }
                if (hit >= 0) {
                    host.mediaCmd(hit)
                    expandUntil = SystemClock.uptimeMillis() + 6000
                    removeCallbacks(expire); postDelayed(expire, 6000)
                } else if (e.x < ix + dp(90f) && e.y < iy + dp(90f)) {
                    host.openMediaApp() // tap the artwork
                } else {
                    expanded = false; retarget()
                }
            }
            Kind.IDLE -> if (st.pullDown && st.featAssistant) host.openAsk()
            Kind.REPLY -> { ai = AiState.Off; aiUntil = 0; host.cancelAi(); retarget() }
            Kind.TYPE -> host.closeAsk()
            Kind.TIMER, Kind.THINK -> {}
        }
        invalidate()
        return true
    }

    override fun onConfigurationChanged(newConfig: android.content.res.Configuration?) {
        super.onConfigurationChanged(newConfig)
        host.configChanged()
    }

    override fun onDetachedFromWindow() {
        super.onDetachedFromWindow()
        removeCallbacks(expire)
        Choreographer.getInstance().removeFrameCallback(frame)
        animating = false
    }

    companion object {
        /** Pull-down: how far (dp, after rubber-banding) opens the question box, and the most it stretches. */
        const val PULL_OPEN = 44f
        const val PULL_MAX = 90f
    }

    init {
        applySettings()
        retarget()
    }
}
