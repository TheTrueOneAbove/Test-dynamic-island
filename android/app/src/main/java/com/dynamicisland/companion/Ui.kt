package com.dynamicisland.companion

import android.animation.ValueAnimator
import android.content.Context
import android.graphics.*
import android.graphics.drawable.GradientDrawable
import android.view.Gravity
import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import android.widget.LinearLayout
import android.widget.TextView

/** Tiny hand-rolled design system (framework Views only). */
object Pal {
    val bg = Color.parseColor("#07070B")
    val card = Color.parseColor("#13131B")
    val stroke = Color.parseColor("#23232F")
    val text = Color.parseColor("#F4F4F8")
    val sub = Color.parseColor("#8E8EA0")
    val a1 = Color.parseColor("#8B7BFF")
    val a2 = Color.parseColor("#3DE0D0")
    val ok = Color.parseColor("#4ADE80")
    val warn = Color.parseColor("#FBBF24")
    val bad = Color.parseColor("#F87171")
    val track = Color.parseColor("#2C2C3A")
}

fun Context.dp(v: Float) = v * resources.displayMetrics.density
fun Context.dpi(v: Int) = (v * resources.displayMetrics.density).toInt()

fun Context.rounded(color: Int, radius: Float, strokeColor: Int = 0, strokeDp: Float = 0f) = GradientDrawable().apply {
    setColor(color); cornerRadius = dp(radius)
    if (strokeDp > 0) setStroke(dp(strokeDp).toInt().coerceAtLeast(1), strokeColor)
}

fun Context.text(s: String, sizeSp: Float = 14f, color: Int = Pal.text, medium: Boolean = false) = TextView(this).apply {
    text = s; textSize = sizeSp; setTextColor(color)
    typeface = if (medium) Typeface.create("sans-serif-medium", Typeface.NORMAL) else Typeface.SANS_SERIF
    includeFontPadding = false
}

fun Context.card(): LinearLayout = LinearLayout(this).apply {
    orientation = LinearLayout.VERTICAL
    background = rounded(Pal.card, 24f, Pal.stroke, 1f)
    setPadding(dpi(18), dpi(18), dpi(18), dpi(18))
    layoutParams = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply { bottomMargin = dpi(14) }
}

fun Context.sectionTitle(s: String) = text(s.uppercase(), 11f, Pal.sub, true).apply {
    letterSpacing = 0.12f
    setPadding(0, 0, 0, dpi(12))
}

fun Context.pillButton(label: String, filled: Boolean = true, onClick: () -> Unit) = TextView(this).apply {
    text = label; textSize = 13f; gravity = Gravity.CENTER
    typeface = Typeface.create("sans-serif-medium", Typeface.NORMAL)
    setTextColor(if (filled) Color.parseColor("#0A0A10") else Pal.text)
    background = if (filled) GradientDrawable(GradientDrawable.Orientation.LEFT_RIGHT, intArrayOf(Pal.a1, Pal.a2)).apply { cornerRadius = dp(22f) }
    else rounded(Color.TRANSPARENT, 22f, Pal.stroke, 1f)
    setPadding(dpi(16), dpi(10), dpi(16), dpi(10))
    setOnClickListener { onClick() }
    isClickable = true
}

/** Animated on/off switch. */
class ToggleView(ctx: Context, on: Boolean, private val onChange: (Boolean) -> Unit) : View(ctx) {
    var on = on
        private set
    private var t = if (on) 1f else 0f
    private val p = Paint(Paint.ANTI_ALIAS_FLAG)
    private val rect = RectF()

    init {
        layoutParams = LinearLayout.LayoutParams(ctx.dpi(52), ctx.dpi(30))
        setOnClickListener { set(!this.on, true) }
    }

    fun set(v: Boolean, notify: Boolean) {
        if (v == on && !notify) return
        on = v
        ValueAnimator.ofFloat(t, if (v) 1f else 0f).apply {
            duration = 180
            addUpdateListener { t = it.animatedValue as Float; invalidate() }
            start()
        }
        if (notify) onChange(v)
    }

    override fun onDraw(c: Canvas) {
        val w = width.toFloat(); val h = height.toFloat()
        rect.set(0f, 0f, w, h)
        p.shader = LinearGradient(0f, 0f, w, 0f, intArrayOf(blend(Pal.track, Pal.a1, t), blend(Pal.track, Pal.a2, t)), null, Shader.TileMode.CLAMP)
        c.drawRoundRect(rect, h / 2, h / 2, p)
        p.shader = null
        p.color = Color.WHITE
        val r = h / 2 - context.dp(3f)
        val cx = h / 2 + (w - h) * t
        c.drawCircle(cx, h / 2, r, p)
    }

    private fun blend(a: Int, b: Int, t: Float) = Color.rgb(
        (Color.red(a) + (Color.red(b) - Color.red(a)) * t).toInt(),
        (Color.green(a) + (Color.green(b) - Color.green(a)) * t).toInt(),
        (Color.blue(a) + (Color.blue(b) - Color.blue(a)) * t).toInt(),
    )
}

fun Context.toggleRow(title: String, sub: String?, on: Boolean, onChange: (Boolean) -> Unit): LinearLayout = LinearLayout(this).apply {
    orientation = LinearLayout.HORIZONTAL; gravity = Gravity.CENTER_VERTICAL
    setPadding(0, dpi(8), 0, dpi(8))
    val col = LinearLayout(context).apply { orientation = LinearLayout.VERTICAL }
    col.addView(text(title, 15f, Pal.text, true))
    if (sub != null) col.addView(text(sub, 12f, Pal.sub).apply { setPadding(0, dpi(3), 0, 0) })
    addView(col, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f).apply { rightMargin = dpi(12) })
    val tg = ToggleView(context, on, onChange)
    addView(tg)
    setOnClickListener { tg.performClick() }
}

/** Segmented control. */
fun Context.segmented(options: List<String>, selected: Int, onSelect: (Int) -> Unit): LinearLayout {
    val box = LinearLayout(this).apply {
        orientation = LinearLayout.HORIZONTAL
        background = rounded(Color.parseColor("#0C0C12"), 16f, Pal.stroke, 1f)
        setPadding(dpi(4), dpi(4), dpi(4), dpi(4))
    }
    val views = ArrayList<TextView>()
    fun paint(sel: Int) = views.forEachIndexed { i, v ->
        if (i == sel) {
            v.background = GradientDrawable(GradientDrawable.Orientation.LEFT_RIGHT, intArrayOf(Pal.a1, Pal.a2)).apply { cornerRadius = dp(12f) }
            v.setTextColor(Color.parseColor("#0A0A10"))
        } else { v.background = null; v.setTextColor(Pal.sub) }
    }
    options.forEachIndexed { i, o ->
        val v = text(o, 14f, Pal.sub, true).apply {
            gravity = Gravity.CENTER; setPadding(0, dpi(11), 0, dpi(11))
            setOnClickListener { paint(i); onSelect(i) }
        }
        views.add(v)
        box.addView(v, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
    }
    paint(selected)
    return box
}

/** Faux phone screen the live preview island is drawn over. */
class Backdrop(ctx: Context) : View(ctx) {
    private val p = Paint(Paint.ANTI_ALIAS_FLAG)
    private val rect = RectF()
    override fun onDraw(c: Canvas) {
        val w = width.toFloat(); val h = height.toFloat()
        val r = context.dp(22f)
        rect.set(0f, 0f, w, h)
        p.shader = LinearGradient(0f, 0f, w, h, Color.parseColor("#2A2548"), Color.parseColor("#0E1A2B"), Shader.TileMode.CLAMP)
        c.drawRoundRect(rect, r, r, p)
        p.shader = RadialGradient(w * 0.75f, h * 0.95f, w * 0.6f, Color.parseColor("#553DE0D0"), Color.TRANSPARENT, Shader.TileMode.CLAMP)
        c.drawRoundRect(rect, r, r, p)
        p.shader = null
        p.color = Color.parseColor("#CCFFFFFF"); p.textSize = context.dp(11f); p.typeface = Typeface.create("sans-serif-medium", Typeface.NORMAL)
        c.drawText("9:41", context.dp(20f), context.dp(26f), p)
        val bw = context.dp(22f); val bx = w - context.dp(20f) - bw
        p.style = Paint.Style.STROKE; p.strokeWidth = context.dp(1.2f)
        rect.set(bx, context.dp(17f), bx + bw, context.dp(27f)); c.drawRoundRect(rect, context.dp(3f), context.dp(3f), p)
        p.style = Paint.Style.FILL
        rect.set(bx + context.dp(2f), context.dp(19f), bx + bw * 0.7f, context.dp(25f)); c.drawRoundRect(rect, context.dp(1.5f), context.dp(1.5f), p)
    }
}
