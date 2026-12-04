package com.dynamicisland.companion

import android.app.PendingIntent
import android.content.Context
import android.graphics.*
import android.os.SystemClock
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

/** The island itself: one View, custom Canvas drawing, spring-animated geometry. */
class IslandView(ctx: Context, private val host: Host, private val st: Settings) : View(ctx) {

    interface Host {
        fun mediaCmd(cmd: Int) // 0 prev, 1 play/pause, 2 next
        fun toastTap(pi: PendingIntent?)
        fun applyWindow(wPx: Int, hPx: Int, touchable: Boolean)
        fun openMediaApp()
        fun configChanged() {}
    }

    private enum class Kind { IDLE, MEDIA_C, MEDIA_X, TOAST }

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

    private val sw = Spring()
    private val sh = Spring()
    private val sr = Spring()
    private var ca = 0f
    private var kind = Kind.IDLE
    private var lastFrame = 0L
    private var animating = false
    private var theme = st.effectiveTheme()
    private var notch = st.notch
    private var shift = 0f

    private val fill = Paint(Paint.ANTI_ALIAS_FLAG)
    private val stroke = Paint(Paint.ANTI_ALIAS_FLAG).apply { style = Paint.Style.STROKE }
    private val p = Paint(Paint.ANTI_ALIAS_FLAG)
    private val tTitle = Paint(Paint.ANTI_ALIAS_FLAG).apply { typeface = Typeface.create("sans-serif-medium", Typeface.NORMAL) }
    private val tSub = Paint(Paint.ANTI_ALIAS_FLAG).apply { typeface = Typeface.SANS_SERIF }
    private val tSmall = Paint(Paint.ANTI_ALIAS_FLAG).apply { typeface = Typeface.SANS_SERIF }
    private val path = Path()
    private val rect = RectF()
    private val shaderMatrix = Matrix()

    private val frame = Choreographer.FrameCallback { onFrame(it) }
    private val expire = Runnable { tick() }


    // ---------- public state ----------
    private fun applyScale() {
        u = density * st.scale
        tTitle.textSize = dp(15f); tSub.textSize = dp(12.5f); tSmall.textSize = dp(11f)
        stroke.strokeWidth = dp(1f)
    }

    fun applySettings() {
        applyScale()
        theme = st.effectiveTheme()
        notch = st.notch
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
        retarget()
        invalidate()
    }

    private fun idleH() = if (cutoutH > 0) cutoutH + dp(if (notch) 0f else 6f) else dp(if (notch) 30f else 28f)
    private fun idleW() = if (cutoutW > 0) cutoutW + dp(if (notch) 14f else 18f) else dp(if (notch) 150f else 100f)
    private fun topY(): Float = when {
        preview -> dp(16f)
        notch -> 0f
        cutoutH > 0 -> maxOf(dp(3f), cutoutCy - idleH() / 2f) + dp(st.offsetY.toFloat())
        statusBarH > 0 -> maxOf(dp(3f), (statusBarH - idleH()) / 2f) + dp(st.offsetY.toFloat())
        else -> dp(8f) + dp(st.offsetY.toFloat())
    }

    private fun kindNow(): Kind = when {
        toast != null -> Kind.TOAST
        media != null && expanded -> Kind.MEDIA_X
        media != null -> Kind.MEDIA_C
        else -> Kind.IDLE
    }

    private fun targetFor(k: Kind): FloatArray {
        val maxW = scrW() - dp(24f)
        return when (k) {
            Kind.IDLE -> if (st.idleVisible) floatArrayOf(idleW(), idleH(), idleH() / 2f) else floatArrayOf(0f, 0f, 0f)
            Kind.MEDIA_C -> floatArrayOf(minOf(maxOf(idleW() + dp(110f), dp(230f)), maxW), maxOf(idleH(), dp(36f)), maxOf(idleH(), dp(36f)) / 2f)
            Kind.MEDIA_X -> floatArrayOf(minOf(dp(350f), maxW), dp(138f), dp(34f))
            Kind.TOAST -> floatArrayOf(minOf(dp(340f), maxW), dp(68f), dp(32f))
        }
    }

    private fun retarget() {
        val k = kindNow()
        if (k != kind) {
            kind = k
            ca = 0f
        }
        val t = targetFor(k)
        sw.target = t[0]; sh.target = t[1]; sr.target = t[2]
        // Window must be large enough for the animation, never larger than needed once settled.
        pushWindow(maxOf(sw.x, t[0]), maxOf(sh.x, t[1]), k != Kind.IDLE || false)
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
        val hh = topY() + h + dp(2f)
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
        sw.step(dt); sh.step(dt); sr.step(dt)
        ca = minOf(1f, ca + dt * 5.5f)
        val eps = 0.4f
        val done = sw.settled(eps) && sh.settled(eps) && sr.settled(eps) && ca >= 1f
        if (done) {
            sw.finish(); sh.finish(); sr.finish()
            val t = targetFor(kind)
            pushWindow(t[0], t[1], kind != Kind.IDLE)
        }
        invalidate()
        if (done) {
            animating = false
        } else {
            Choreographer.getInstance().postFrameCallback(frame)
        }
    }

    // ---------- drawing ----------
    private fun withAlpha(c: Int, a: Float) = Color.argb((Color.alpha(c) * a.coerceIn(0f, 1f)).toInt(), Color.red(c), Color.green(c), Color.blue(c))

    override fun onDraw(c: Canvas) {
        val w = sw.x
        val h = sh.x
        if (w < 2f || h < 2f) return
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

        // silhouette
        buildShape(ix, iy, w, h, rad)
        if (theme.top == theme.bot) {
            fill.shader = null; fill.color = theme.top
        } else {
            fill.shader = LinearGradient(0f, iy, 0f, iy + h, theme.top, theme.bot, Shader.TileMode.CLAMP)
        }
        c.drawPath(path, fill)
        fill.shader = null
        if (!oled && !notch) {
            stroke.color = withAlpha(accent, 0.22f)
            c.drawPath(path, stroke)
        }

        c.save()
        rect.set(ix + dp(2f), iy, ix + w - dp(2f), iy + h)
        c.clipRect(rect)
        when (kind) {
            Kind.IDLE -> {}
            Kind.MEDIA_C -> drawCompact(c, ix, iy, w, h, accent, accent2, txt, a)
            Kind.MEDIA_X -> drawExpanded(c, ix, iy, w, h, accent, accent2, txt, sub, a)
            Kind.TOAST -> drawToast(c, ix, iy, w, h, accent, accent2, txt, sub, a)
        }
        c.restore()

        // equaliser needs periodic redraws while playing; keep it at ~20 fps.
        if (!animating && media?.playing == true && (kind == Kind.MEDIA_C || kind == Kind.MEDIA_X)) {
            postInvalidateDelayed(50)
        }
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
    override fun onTouchEvent(e: MotionEvent): Boolean {
        if (e.actionMasked != MotionEvent.ACTION_UP) return e.actionMasked == MotionEvent.ACTION_DOWN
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
            Kind.IDLE -> {}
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

    init {
        applySettings()
        retarget()
    }
}
