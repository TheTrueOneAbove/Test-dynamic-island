package com.dynamicisland.companion

import android.Manifest
import android.app.Activity
import android.app.NotificationManager
import android.content.ClipData
import android.content.ClipboardManager
import android.content.ComponentName
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.*
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.os.PowerManager
import android.provider.Settings as AndroidSettings
import android.service.notification.NotificationListenerService
import android.graphics.drawable.GradientDrawable
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.widget.*

/** Setup, live preview and style picker. Framework Views only – no AndroidX. */
class MainActivity : Activity() {
    private lateinit var st: Settings
    private lateinit var preview: IslandView
    private lateinit var masterToggle: ToggleView
    private lateinit var masterSub: TextView
    private val ui = Handler(Looper.getMainLooper())

    private class Row(val dot: View, val sub: TextView, val btn: TextView)
    private lateinit var rOverlay: Row
    private lateinit var rListener: Row
    private lateinit var rBattery: Row
    private lateinit var rNotif: Row
    private lateinit var help: LinearLayout
    private lateinit var diag: TextView
    private val swatches = ArrayList<Pair<Theme, SwatchView>>()

    private var resumed = false
    private var demoStep = 0
    private var demoPaused = false
    private val demoArt: Bitmap by lazy { makeArt() }

    override fun onCreate(b: Bundle?) {
        super.onCreate(b)
        st = Settings(this)
        window.statusBarColor = Pal.bg
        window.navigationBarColor = Pal.bg

        val root = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL; setPadding(dpi(16), dpi(24), dpi(16), dpi(40)) }
        setContentView(ScrollView(this).apply { setBackgroundColor(Pal.bg); isVerticalScrollBarEnabled = false; addView(root) })

        // ---- header ----
        root.addView(LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL; setPadding(dpi(4), 0, 0, dpi(18))
            addView(text("Dynamic Island", 30f, Pal.text, true))
            addView(text("Music, video, calls & notifications — in an island over your camera.", 14f, Pal.sub).apply { setPadding(0, dpi(6), 0, 0) })
        })

        // ---- master switch ----
        val master = card().apply {
            background = GradientDrawable(GradientDrawable.Orientation.LEFT_RIGHT, intArrayOf(Color.parseColor("#2B2457"), Color.parseColor("#12333A"))).apply { cornerRadius = dp(24f); setStroke(dpi(1), Pal.stroke) }
            orientation = LinearLayout.HORIZONTAL; gravity = Gravity.CENTER_VERTICAL
        }
        val mcol = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL }
        mcol.addView(text("Island", 20f, Pal.text, true))
        masterSub = text("", 13f, Pal.sub).apply { setPadding(0, dpi(4), 0, 0) }
        mcol.addView(masterSub)
        master.addView(mcol, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
        masterToggle = ToggleView(this, st.enabled) { on -> setEnabled(on) }
        master.addView(masterToggle)
        root.addView(master)

        // ---- live preview ----
        val pc = card().apply { setPadding(dpi(14), dpi(14), dpi(14), dpi(14)) }
        pc.addView(sectionTitle("Live preview").apply { setPadding(dpi(4), 0, 0, dpi(10)) })
        val stage = FrameLayout(this)
        stage.addView(Backdrop(this), FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT))
        preview = IslandView(this, object : IslandView.Host {
            override fun mediaCmd(cmd: Int) {}
            override fun toastTap(pi: android.app.PendingIntent?) {}
            override fun applyWindow(wPx: Int, hPx: Int, touchable: Boolean) {}
            override fun openMediaApp() {}
        }, st).apply { preview = true }
        stage.addView(preview, FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT))
        pc.addView(stage, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dpi(190)))
        val chips = LinearLayout(this).apply { orientation = LinearLayout.HORIZONTAL; setPadding(0, dpi(12), 0, 0) }
        listOf("Idle" to 0, "Music" to 1, "Expanded" to 2, "Message" to 3, "Charging" to 4).forEach { (n, i) ->
            chips.addView(pillButton(n, false) { demoPaused = true; showDemo(i); ui.removeCallbacks(resumeDemo); ui.postDelayed(resumeDemo, 9000) }.apply { textSize = 12f; setPadding(dpi(12), dpi(8), dpi(12), dpi(8)) },
                LinearLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply { rightMargin = dpi(8) })
        }
        pc.addView(HorizontalScrollView(this).apply { isHorizontalScrollBarEnabled = false; addView(chips) })
        root.addView(pc)

        // ---- setup ----
        val setup = card()
        setup.addView(sectionTitle("Setup"))
        rOverlay = addRow(setup, "Display over other apps", "Required — lets the island appear on top of every app.", "Grant") {
            startActivity(Intent(AndroidSettings.ACTION_MANAGE_OVERLAY_PERMISSION, Uri.parse("package:$packageName")))
        }
        rListener = addRow(setup, "Notification access", "For music, videos, calls and notifications.", "Grant") {
            runCatching { startActivity(Intent(AndroidSettings.ACTION_NOTIFICATION_LISTENER_SETTINGS)) }
        }
        help = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            background = rounded(Color.parseColor("#1B1730"), 14f, Color.parseColor("#3A3166"), 1f)
            setPadding(dpi(14), dpi(12), dpi(14), dpi(12))
            addView(text("Can't switch it on, or it's greyed out?", 13f, Pal.text, true))
            addView(text("Android blocks sideloaded apps from this permission until you allow it: open App info → tap ⋮ (top right) → “Allow restricted settings”, then grant Notification access again.", 12f, Pal.sub).apply { setPadding(0, dpi(6), 0, dpi(10)); setLineSpacing(0f, 1.15f) })
            addView(pillButton("Open App info", false) {
                startActivity(Intent(AndroidSettings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.parse("package:$packageName")))
            }.apply { textSize = 12f })
        }
        setup.addView(help, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply { topMargin = dpi(4); bottomMargin = dpi(8) })
        rBattery = addRow(setup, "Keep running in background", "Optional — stops your phone's battery saver from closing the island.", "Allow") {
            runCatching { startActivity(Intent(AndroidSettings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS, Uri.parse("package:$packageName"))) }
                .onFailure { startActivity(Intent(AndroidSettings.ACTION_IGNORE_BATTERY_OPTIMIZATION_SETTINGS)) }
        }
        rNotif = addRow(setup, "Status notification", "Optional — Android needs a small “running” notification to keep the island alive.", "Allow") {
            if (Build.VERSION.SDK_INT >= 33) requestPermissions(arrayOf(Manifest.permission.POST_NOTIFICATIONS), 1)
        }
        root.addView(setup)

        // ---- style ----
        val style = card()
        style.addView(sectionTitle("Style"))
        style.addView(text("Shape", 13f, Pal.sub).apply { setPadding(0, 0, 0, dpi(8)) })
        style.addView(segmented(listOf("Pill", "Notch"), if (st.notch) 1 else 0) { st.notch = it == 1; changed() })
        style.addView(space(10))
        style.addView(toggleRow("OLED mode", "True black, no glow — saves battery on OLED screens.", st.oled) { st.oled = it; changed() })
        style.addView(toggleRow("Tint with artwork", "Island colors follow the album art or video thumbnail.", st.dynamicAccent) { st.dynamicAccent = it; changed() })
        style.addView(toggleRow("Show idle pill", "Keep a small pill over the camera when nothing is playing.", st.idleVisible) { st.idleVisible = it; changed() })
        style.addView(toggleRow("Hide in landscape", "Gets out of the way of fullscreen video.", st.hideLandscape) { st.hideLandscape = it; changed() })
        style.addView(space(8))
        style.addView(text("Color theme", 13f, Pal.sub).apply { setPadding(0, 0, 0, dpi(10)) })
        val row = LinearLayout(this).apply { orientation = LinearLayout.HORIZONTAL }
        for (t in Themes.all) {
            val sw = SwatchView(this, t).apply { setOnClickListener { st.theme = t.name; refreshSwatches(); changed() } }
            swatches.add(t to sw)
            row.addView(sw, LinearLayout.LayoutParams(dpi(86), dpi(84)).apply { rightMargin = dpi(10) })
        }
        style.addView(HorizontalScrollView(this).apply { isHorizontalScrollBarEnabled = false; addView(row) })
        style.addView(space(14))
        style.addView(sliderRow("Size", (st.scale * 100).toInt().toString() + "%", ((st.scale - 0.8f) * 100).toInt(), 50) { p ->
            st.scale = 0.8f + p / 100f; changed(); "${(st.scale * 100).toInt()}%"
        })
        style.addView(sliderRow("Vertical position", "${st.offsetY} dp", st.offsetY + 10, 50) { p ->
            st.offsetY = p - 10; changed(); "${st.offsetY} dp"
        })
        root.addView(style)
        refreshSwatches()

        // ---- test ----
        val test = card()
        test.addView(sectionTitle("Try it on your phone"))
        test.addView(text("The island must be switched on. Music and message tests also work without notification access.", 12.5f, Pal.sub).apply { setPadding(0, 0, 0, dpi(12)) })
        val trow = LinearLayout(this).apply { orientation = LinearLayout.HORIZONTAL }
        fun tbtn(n: String, f: () -> Unit) = pillButton(n, true) {
            if (!Island.running) Toast.makeText(this, "Turn the island on first.", Toast.LENGTH_SHORT).show() else f()
        }.apply { textSize = 12.5f; setPadding(dpi(14), dpi(10), dpi(14), dpi(10)) }
        trow.addView(tbtn("Message") { Island.toast(ToastInfo("Alex", "Are we still on for tonight? 🙂", null, null), 4000) }, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f).apply { rightMargin = dpi(8) })
        trow.addView(tbtn("Charging") { Island.toast(ToastInfo("Charging", "83%", null, null, 1, 83), 3000) }, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f).apply { rightMargin = dpi(8) })
        trow.addView(tbtn("Music") {
            Island.setMedia(MediaInfo("Blinding Lights", "The Weeknd", demoArt, Color.rgb(255, 90, 120), true, 42_000, 200_000))
            ui.postDelayed({ if (!Status.listenerConnected || Status.mediaLine == null) Island.setMedia(null) }, 8000)
        }, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
        test.addView(trow)
        root.addView(test)

        // ---- diagnostics ----
        val dg = card()
        dg.addView(sectionTitle("Diagnostics"))
        diag = text("", 12f, Pal.sub).apply { typeface = Typeface.MONOSPACE; setLineSpacing(0f, 1.2f) }
        dg.addView(diag)
        dg.addView(pillButton("Copy diagnostics", false) {
            (getSystemService(CLIPBOARD_SERVICE) as ClipboardManager).setPrimaryClip(ClipData.newPlainText("diagnostics", diag.text))
            Toast.makeText(this, "Copied", Toast.LENGTH_SHORT).show()
        }.apply { textSize = 12f }, LinearLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply { topMargin = dpi(12) })
        root.addView(dg)

        root.addView(text("Independent project. “Dynamic Island” is used descriptively.", 11f, Pal.sub).apply { gravity = Gravity.CENTER; setPadding(0, dpi(6), 0, 0) })

        showDemo(0)
        ui.postDelayed(demoLoop, 1800)
    }

    // ---------- helpers ----------
    private fun space(h: Int) = View(this).apply { layoutParams = LinearLayout.LayoutParams(1, dpi(h)) }

    private fun addRow(parent: LinearLayout, title: String, sub: String, btn: String, onClick: () -> Unit): Row {
        val r = LinearLayout(this).apply { orientation = LinearLayout.HORIZONTAL; gravity = Gravity.CENTER_VERTICAL; setPadding(0, dpi(10), 0, dpi(10)) }
        val dot = View(this).apply { background = rounded(Pal.sub, 10f) }
        r.addView(dot, LinearLayout.LayoutParams(dpi(10), dpi(10)).apply { rightMargin = dpi(14) })
        val col = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL }
        col.addView(text(title, 15f, Pal.text, true))
        val s = text(sub, 12f, Pal.sub).apply { setPadding(0, dpi(3), 0, 0); setLineSpacing(0f, 1.1f) }
        col.addView(s)
        r.addView(col, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f).apply { rightMargin = dpi(10) })
        val b = pillButton(btn, true, onClick).apply { textSize = 12.5f; setPadding(dpi(14), dpi(9), dpi(14), dpi(9)) }
        r.addView(b)
        parent.addView(r)
        return Row(dot, s, b)
    }

    private fun sliderRow(label: String, initial: String, progress: Int, max: Int, onChange: (Int) -> String): LinearLayout = LinearLayout(this).apply {
        orientation = LinearLayout.VERTICAL; setPadding(0, dpi(4), 0, dpi(4))
        val head = LinearLayout(context).apply { orientation = LinearLayout.HORIZONTAL }
        head.addView(text(label, 13f, Pal.sub), LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
        val v = text(initial, 13f, Pal.text, true)
        head.addView(v)
        addView(head)
        addView(SeekBar(context).apply {
            this.max = max; this.progress = progress.coerceIn(0, max)
            progressTintList = android.content.res.ColorStateList.valueOf(Pal.a1)
            thumbTintList = android.content.res.ColorStateList.valueOf(Pal.a2)
            progressBackgroundTintList = android.content.res.ColorStateList.valueOf(Pal.track)
            setOnSeekBarChangeListener(object : SeekBar.OnSeekBarChangeListener {
                override fun onProgressChanged(s: SeekBar?, p: Int, fromUser: Boolean) { if (fromUser) v.text = onChange(p) }
                override fun onStartTrackingTouch(s: SeekBar?) {}
                override fun onStopTrackingTouch(s: SeekBar?) {}
            })
        })
    }

    private fun refreshSwatches() = swatches.forEach { (t, v) -> v.chosen = t.name == st.theme; v.invalidate() }

    private fun changed() {
        preview.applySettings()
    }

    private fun setEnabled(on: Boolean) {
        if (on) {
            if (!Island.canDraw(this)) {
                masterToggle.set(false, false)
                Toast.makeText(this, "Allow “Display over other apps” first.", Toast.LENGTH_LONG).show()
                startActivity(Intent(AndroidSettings.ACTION_MANAGE_OVERLAY_PERMISSION, Uri.parse("package:$packageName")))
                return
            }
            st.enabled = true
            OverlayService.start(this)
            ui.postDelayed({ Status.lastError?.let { Toast.makeText(this, it, Toast.LENGTH_LONG).show() }; refresh() }, 700)
        } else {
            st.enabled = false
            OverlayService.stop(this)
        }
        refresh()
    }

    // ---------- demo ----------
    private val resumeDemo = Runnable { demoPaused = false }
    private val demoLoop: Runnable = object : Runnable {
        override fun run() {
            if (!demoPaused && resumed) { demoStep = (demoStep + 1) % 5; showDemo(demoStep) }
            ui.postDelayed(this, 2800)
        }
    }

    private fun demoMedia() = MediaInfo("Blinding Lights", "The Weeknd", demoArt, Color.rgb(255, 90, 120), true, 42_000, 200_000)

    private fun showDemo(i: Int) {
        demoStep = i
        preview.clearToast()
        when (i) {
            0 -> { preview.setMedia(null) }
            1 -> { preview.setMedia(demoMedia()); preview.setExpanded(false) }
            2 -> { preview.setMedia(demoMedia()); preview.setExpanded(true) }
            3 -> { preview.setExpanded(false); preview.setMedia(null); preview.showToast(ToastInfo("Alex", "Are we still on for tonight? 🙂", null, null), 2600) }
            4 -> { preview.setExpanded(false); preview.setMedia(null); preview.showToast(ToastInfo("Charging", "83%", null, null, 1, 83), 2400) }
        }
    }

    private fun makeArt(): Bitmap {
        val b = Bitmap.createBitmap(160, 160, Bitmap.Config.ARGB_8888)
        val c = Canvas(b); val p = Paint(Paint.ANTI_ALIAS_FLAG)
        p.shader = LinearGradient(0f, 0f, 160f, 160f, Color.rgb(255, 70, 110), Color.rgb(255, 160, 60), Shader.TileMode.CLAMP)
        c.drawRect(0f, 0f, 160f, 160f, p)
        p.shader = null; p.color = Color.argb(70, 255, 255, 255)
        c.drawCircle(60f, 110f, 54f, p); p.color = Color.argb(60, 30, 0, 40); c.drawCircle(120f, 40f, 40f, p)
        return b
    }

    // ---------- status ----------
    private val tick: Runnable = object : Runnable {
        override fun run() { refresh(); if (resumed) ui.postDelayed(this, 1500) }
    }

    private fun listenerGranted(): Boolean =
        if (Build.VERSION.SDK_INT >= 27) getSystemService(NotificationManager::class.java).isNotificationListenerAccessGranted(ComponentName(this, IslandService::class.java))
        else AndroidSettings.Secure.getString(contentResolver, "enabled_notification_listeners")?.contains(packageName) == true

    private fun setRow(r: Row, state: Int, sub: String? = null, btnVisible: Boolean) {
        (r.dot.background as GradientDrawable).setColor(when (state) { 2 -> Pal.ok; 1 -> Pal.warn; else -> Pal.bad })
        sub?.let { r.sub.text = it }
        r.btn.visibility = if (btnVisible) View.VISIBLE else View.GONE
    }

    private fun refresh() {
        val overlay = Island.canDraw(this)
        val listener = listenerGranted()
        val battery = getSystemService(PowerManager::class.java).isIgnoringBatteryOptimizations(packageName)
        val notif = Build.VERSION.SDK_INT < 33 || checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) == PackageManager.PERMISSION_GRANTED

        setRow(rOverlay, if (overlay) 2 else 0, btnVisible = !overlay)
        setRow(rListener, if (listener) 2 else 1, if (listener) "Connected — music, video & notifications enabled." else "For music, videos, calls and notifications.", !listener)
        setRow(rBattery, if (battery) 2 else 1, btnVisible = !battery)
        setRow(rNotif, if (notif) 2 else 1, btnVisible = !notif)
        help.visibility = if (!listener) View.VISIBLE else View.GONE

        masterToggle.set(st.enabled && Island.running || (st.enabled && overlay), false)
        masterSub.text = when {
            !overlay -> "Grant “Display over other apps” below to start."
            Island.running -> "Running — look at the top of your screen."
            st.enabled -> "Starting…"
            else -> "Off. Switch on to show the island."
        }

        diag.text = buildString {
            append("island      : ${if (Island.running) "running" else "stopped"}\n")
            append("overlay perm: ${if (overlay) "granted" else "MISSING"}\n")
            append("listener    : ${if (Status.listenerConnected) "connected" else if (listener) "granted, not bound" else "not granted"}\n")
            append("media       : ${Status.mediaLine ?: "none"}\n")
            append("display     : ${Status.cutoutLine}\n")
            append("android     : ${Build.VERSION.RELEASE} (API ${Build.VERSION.SDK_INT}), ${Build.MANUFACTURER} ${Build.MODEL}\n")
            append("error       : ${Status.lastError ?: "-"}")
        }
        if (st.enabled && overlay && !Island.running) OverlayService.start(this)
        if (listener && !Status.listenerConnected) NotificationListenerService.requestRebind(ComponentName(this, IslandService::class.java))
    }

    override fun onResume() {
        super.onResume()
        resumed = true
        refresh()
        ui.postDelayed(tick, 1500)
    }

    override fun onPause() {
        resumed = false
        ui.removeCallbacks(tick)
        super.onPause()
    }

    override fun onDestroy() {
        ui.removeCallbacksAndMessages(null)
        super.onDestroy()
    }
}

/** A mini island showing a theme's colors. */
class SwatchView(ctx: android.content.Context, private val t: Theme) : View(ctx) {
    var chosen = false
    private val p = Paint(Paint.ANTI_ALIAS_FLAG)
    private val r = RectF()

    override fun onDraw(c: Canvas) {
        val w = width.toFloat(); val h = height.toFloat()
        val d = context.dp(1f)
        // card
        r.set(0f, 0f, w, h - context.dp(22f))
        p.shader = null; p.style = Paint.Style.FILL; p.color = Color.parseColor("#0C0C12")
        c.drawRoundRect(r, context.dp(16f), context.dp(16f), p)
        // mini pill
        val pw = w * 0.62f; val ph = context.dp(18f)
        r.set((w - pw) / 2, context.dp(14f), (w + pw) / 2, context.dp(14f) + ph)
        p.shader = LinearGradient(0f, r.top, 0f, r.bottom, t.top, t.bot, Shader.TileMode.CLAMP)
        c.drawRoundRect(r, ph / 2, ph / 2, p)
        p.shader = null; p.style = Paint.Style.STROKE; p.strokeWidth = d; p.color = Color.argb(70, Color.red(t.accent), Color.green(t.accent), Color.blue(t.accent))
        c.drawRoundRect(r, ph / 2, ph / 2, p)
        p.style = Paint.Style.FILL
        p.color = t.accent; c.drawCircle(r.left + ph / 2, r.centerY(), ph * 0.22f, p)
        p.color = t.accent2
        c.drawRoundRect(r.left + ph, r.centerY() - d * 1.5f, r.right - ph / 2, r.centerY() + d * 1.5f, d, d, p)
        // accent chips
        p.color = t.accent; c.drawCircle(w / 2 - context.dp(9f), context.dp(48f), context.dp(5f), p)
        p.color = t.accent2; c.drawCircle(w / 2 + context.dp(9f), context.dp(48f), context.dp(5f), p)
        // selection ring
        r.set(d, d, w - d, h - context.dp(22f) - d)
        p.style = Paint.Style.STROKE; p.strokeWidth = context.dp(if (chosen) 2.5f else 1f); p.color = if (chosen) Color.WHITE else Pal.stroke
        c.drawRoundRect(r, context.dp(16f), context.dp(16f), p)
        p.style = Paint.Style.FILL; p.color = if (chosen) Pal.text else Pal.sub; p.textSize = context.dp(12f); p.textAlign = Paint.Align.CENTER
        p.typeface = Typeface.create("sans-serif-medium", Typeface.NORMAL)
        c.drawText(t.name, w / 2, h - context.dp(5f), p)
        p.textAlign = Paint.Align.LEFT
    }
}
