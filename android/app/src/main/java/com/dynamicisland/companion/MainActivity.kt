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
        // Lets CI screenshot both looks: am start ... --es look oled
        intent?.getStringExtra("look")?.let { if (it == "oled" || it == "frosted") st.menuStyle = it }
        Pal.apply(st.menuStyle, st.menuFont)
        applyWindowLook()

        val root = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL; setPadding(dpi(16), dpi(24), dpi(16), dpi(40)) }
        setContentView(ScrollView(this).apply { setBackgroundColor(Color.TRANSPARENT); isVerticalScrollBarEnabled = false; addView(root) })

        // ---- header ----
        root.addView(LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL; setPadding(dpi(4), 0, 0, dpi(18))
            addView(text("Dynamic Island", 30f, Pal.text, true))
            addView(text("Music, video, calls & notifications — in an island over your camera.", 14f, Pal.sub).apply { setPadding(0, dpi(6), 0, 0) })
        })

        // ---- master switch ----
        val master = card().apply {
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
        listOf("Idle" to 0, "Music" to 1, "Expanded" to 2, "Message" to 3, "Charging" to 4, "Timer" to 5, "Ask" to 6, "Thinking" to 7, "Reply" to 8).forEach { (n, i) ->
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
            background = rounded(Pal.field, 14f, Pal.stroke, 1f)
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

        // ---- island look ----
        val style = card()
        style.addView(sectionTitle("Island"))
        style.addView(text("Shape", 13f, Pal.sub).apply { setPadding(0, 0, 0, dpi(8)) })
        style.addView(segmented(listOf("Pill", "Notch"), if (st.notch) 1 else 0) { st.notch = it == 1; changed() })
        style.addView(space(12))
        style.addView(text("Material", 13f, Pal.sub).apply { setPadding(0, 0, 0, dpi(8)) })
        style.addView(segmented(listOf("Solid", "Glass", "Liquid glass"), listOf("solid", "glass", "liquid").indexOf(st.material).coerceAtLeast(0)) {
            st.material = listOf("solid", "glass", "liquid")[it]; changed()
        })
        style.addView(space(10))
        style.addView(toggleRow("OLED mode", "True black, no glow — saves battery on OLED screens.", st.oled) { st.oled = it; changed() })
        style.addView(toggleRow("Tint with artwork", "Island colors follow the album art or video thumbnail.", st.dynamicAccent) { st.dynamicAccent = it; changed() })
        style.addView(toggleRow("Show idle pill", "A plain black pill over the camera when nothing is happening.", st.idleVisible) { st.idleVisible = it; changed() })
        style.addView(toggleRow("Hide in landscape", "Gets out of the way of fullscreen video.", st.hideLandscape) { st.hideLandscape = it; changed() })
        style.addView(toggleRow("Reduce motion", "Calmer springs with no overshoot.", st.reduceMotion) { st.reduceMotion = it; changed() })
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

        // ---- features ----
        val feat = card()
        feat.addView(sectionTitle("Features"))
        feat.addView(toggleRow("Music & video", "Now playing, with controls.", st.featMedia) { st.featMedia = it })
        feat.addView(toggleRow("Notifications", "Messages and calls drop down from the island.", st.featNotify) { st.featNotify = it })
        feat.addView(toggleRow("Battery", "Charging and low-battery alerts.", st.featBattery) { st.featBattery = it })
        feat.addView(toggleRow("Timer", "A countdown that lives in the island.", st.featTimer) { st.featTimer = it })
        feat.addView(toggleRow("Assistant", "Ask ${Ai.NAME} from the island.", st.featAssistant) { st.featAssistant = it; changed() })
        root.addView(feat)

        // ---- timer ----
        val tc = card()
        tc.addView(sectionTitle("Timer"))
        tc.addView(sliderRow("Length", "${st.timerMinutes} min", st.timerMinutes - 1, 119) { p ->
            st.timerMinutes = p + 1; "${st.timerMinutes} min"
        })
        val trow0 = LinearLayout(this).apply { orientation = LinearLayout.HORIZONTAL; setPadding(0, dpi(8), 0, 0) }
        trow0.addView(pillButton("Start", true) {
            if (!Island.running) Toast.makeText(this, "Turn the island on first.", Toast.LENGTH_SHORT).show()
            else { Island.startTimer(st.timerMinutes * 60); Toast.makeText(this, "Timer started", Toast.LENGTH_SHORT).show() }
        }, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f).apply { rightMargin = dpi(8) })
        trow0.addView(pillButton("Cancel", false) { Island.cancelTimer() }, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
        tc.addView(trow0)
        tc.addView(text("Or ask the island: “timer 10 minutes”.", 12f, Pal.sub).apply { setPadding(0, dpi(10), 0, 0) })
        root.addView(tc)

        // ---- assistant ----
        root.addView(assistantCard())

        // ---- app look ----
        val look = card()
        look.addView(sectionTitle("App"))
        look.addView(text("Window style", 13f, Pal.sub).apply { setPadding(0, 0, 0, dpi(8)) })
        look.addView(segmented(listOf("Frosted", "OLED"), if (st.menuStyle == "oled") 1 else 0) { st.menuStyle = if (it == 1) "oled" else "frosted"; recreate() })
        look.addView(space(12))
        look.addView(text("Font", 13f, Pal.sub).apply { setPadding(0, 0, 0, dpi(8)) })
        look.addView(segmented(listOf("Modern", "Serif"), if (st.menuFont == "serif") 1 else 0) { st.menuFont = if (it == 1) "serif" else "modern"; recreate() })
        root.addView(look)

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
        // Debug builds only (CI): switch the island on without tapping.
        if ((applicationInfo.flags and android.content.pm.ApplicationInfo.FLAG_DEBUGGABLE) != 0 && intent?.getBooleanExtra("enable", false) == true) setEnabled(true)
    }

    // ---------- look ----------
    /** Frosted: the wallpaper, blurred, behind translucent cards. OLED: pure black. */
    private fun applyWindowLook() {
        window.statusBarColor = Color.TRANSPARENT
        window.navigationBarColor = Color.TRANSPARENT
        if (!Pal.frosted) {
            window.setBackgroundDrawable(android.graphics.drawable.ColorDrawable(Color.BLACK))
            return
        }
        window.addFlags(android.view.WindowManager.LayoutParams.FLAG_SHOW_WALLPAPER)
        var blurred = false
        if (Build.VERSION.SDK_INT >= 31 && windowManager.isCrossWindowBlurEnabled) {
            window.addFlags(android.view.WindowManager.LayoutParams.FLAG_BLUR_BEHIND)
            window.attributes = window.attributes.apply { blurBehindRadius = dpi(48) }
            blurred = true
        }
        // Without real blur, a deeper tint keeps text readable over busy wallpapers.
        window.setBackgroundDrawable(android.graphics.drawable.ColorDrawable(if (blurred) Pal.bg else Color.parseColor("#D90A0A0E")))
    }

    // ---------- assistant ----------
    private fun assistantCard(): LinearLayout {
        val c = card()
        c.addView(sectionTitle("Assistant"))
        c.addView(text("${Ai.NAME} answers from the island. Pull the island down (or tap it) to ask. Keys are encrypted with the Android Keystore and only sent to their provider.", 12.5f, Pal.sub).apply { setPadding(0, 0, 0, dpi(12)); setLineSpacing(0f, 1.15f) })
        val list = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL }
        val keyBox = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL }
        fun build() {
            list.removeAllViews(); keyBox.removeAllViews()
            for (p in Ai.providers) {
                val sel = p.id == st.provider
                val r = LinearLayout(this).apply {
                    orientation = LinearLayout.HORIZONTAL; gravity = Gravity.CENTER_VERTICAL
                    setPadding(dpi(12), dpi(11), dpi(12), dpi(11))
                    background = if (sel) rounded(Color.parseColor("#1FFFFFFF"), 12f) else null
                    setOnClickListener { if (st.provider != p.id) { st.provider = p.id; Ai.history.clear() }; build() }
                }
                r.addView(text(p.name, 14.5f, Pal.text, sel), LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
                r.addView(text(if (st.hasKey(p.id)) "Key saved" else "No key", 12f, Pal.sub))
                if (sel) r.addView(text("  ✓", 14f, Pal.a1, true))
                list.addView(r)
            }
            val p = Ai.provider(st.provider) ?: return
            keyBox.addView(text("${p.name} API key", 13f, Pal.sub).apply { setPadding(0, dpi(14), 0, dpi(8)) })
            val key = field("Paste a key from ${p.keyUrl}", "", true).apply { hint = st.keyFor(p.id)?.let { Secret.mask(it) } ?: "Paste a key from ${p.keyUrl}" }
            keyBox.addView(key)
            val status = text("", 12f, Pal.sub).apply { setPadding(0, dpi(8), 0, 0) }
            val chips = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL }
            val model = field("Model ID (use Test key to list them)", st.modelFor(p.id))
            fun test() {
                status.text = "Checking…"
                Ai.listModels(st, p.id) { r ->
                    r.onSuccess { ms ->
                        status.text = "Key works. ${ms.size} models available."
                        chips.removeAllViews()
                        val row = LinearLayout(this).apply { orientation = LinearLayout.HORIZONTAL }
                        for (m in ms.take(30)) row.addView(pillButton(m, m == st.modelFor(p.id)) { st.setModel(p.id, m); model.setText(m); test() }.apply { textSize = 12f; setPadding(dpi(12), dpi(7), dpi(12), dpi(7)) },
                            LinearLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply { rightMargin = dpi(8) })
                        chips.addView(HorizontalScrollView(this).apply { isHorizontalScrollBarEnabled = false; addView(row) })
                    }.onFailure { status.text = it.message ?: "Failed" }
                }
            }
            val br = LinearLayout(this).apply { orientation = LinearLayout.HORIZONTAL; setPadding(0, dpi(10), 0, 0) }
            br.addView(pillButton("Save key", true) {
                val k = key.text.toString().trim()
                if (k.isEmpty()) return@pillButton
                if (st.setKey(p.id, k)) { key.setText(""); build(); Toast.makeText(this, "Key saved (encrypted)", Toast.LENGTH_SHORT).show() }
            }, LinearLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply { rightMargin = dpi(8) })
            if (st.hasKey(p.id)) {
                br.addView(pillButton("Test key", false) { test() }, LinearLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply { rightMargin = dpi(8) })
                br.addView(pillButton("Remove", false) { st.removeKey(p.id); build() })
            }
            keyBox.addView(br)
            keyBox.addView(status)
            keyBox.addView(text("Model", 13f, Pal.sub).apply { setPadding(0, dpi(14), 0, dpi(8)) })
            keyBox.addView(model)
            model.setOnFocusChangeListener { _, f -> if (!f) model.text.toString().trim().takeIf { it.isNotEmpty() }?.let { st.setModel(p.id, it) } }
            keyBox.addView(chips, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply { topMargin = dpi(8) })
        }
        build()
        c.addView(list)
        c.addView(keyBox)
        c.addView(space(10))
        c.addView(toggleRow("Pull down to ask", "Drag the island down (or tap it) to open the question box.", st.pullDown) { st.pullDown = it; changed() })
        c.addView(text("Tip: Android keeps touches inside the status bar for itself. Add the “Ask Claude” tile to Quick Settings, then swipe down from the top and tap it to ask from anywhere.", 12f, Pal.sub).apply { setPadding(0, dpi(4), 0, dpi(6)); setLineSpacing(0f, 1.15f) })
        if (Build.VERSION.SDK_INT >= 33) c.addView(pillButton("Add the Ask tile", false) {
            getSystemService(android.app.StatusBarManager::class.java).requestAddTileService(
                ComponentName(this, AskTile::class.java), "Ask Claude",
                android.graphics.drawable.Icon.createWithResource(this, R.drawable.ic_stat_island), mainExecutor) {}
        }.apply { textSize = 12.5f }, LinearLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply { topMargin = dpi(4); bottomMargin = dpi(8) })
        c.addView(toggleRow("Read replies aloud", "Uses your phone's best on-device voice.", st.speak) { st.speak = it })
        return c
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
            thumbTintList = android.content.res.ColorStateList.valueOf(Color.WHITE)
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
            if (!demoPaused && resumed) { demoStep = (demoStep + 1) % 9; showDemo(demoStep) }
            ui.postDelayed(this, 2800)
        }
    }

    private fun demoMedia() = MediaInfo("Blinding Lights", "The Weeknd", demoArt, Color.rgb(255, 90, 120), true, 42_000, 200_000)

    private fun showDemo(i: Int) {
        demoStep = i
        preview.clearToast()
        if (i < 5) preview.setTimer(null)
        if (i < 6) preview.setAi(AiState.Off)
        when (i) {
            0 -> { preview.setMedia(null) }
            1 -> { preview.setMedia(demoMedia()); preview.setExpanded(false) }
            2 -> { preview.setMedia(demoMedia()); preview.setExpanded(true) }
            3 -> { preview.setExpanded(false); preview.setMedia(null); preview.showToast(ToastInfo("Alex", "Are we still on for tonight? 🙂", null, null), 2600) }
            4 -> { preview.setExpanded(false); preview.setMedia(null); preview.showToast(ToastInfo("Charging", "83%", null, null, 1, 83), 2400) }
            5 -> { preview.setExpanded(false); preview.setMedia(null); preview.setTimer(TimerInfo("Focus", 25 * 60_000L)) }
            6 -> { preview.setTimer(null); preview.setMedia(null); preview.setAi(AiState.Typing("What's on my calendar?")) }
            7 -> { preview.setTimer(null); preview.setMedia(null); preview.setAi(AiState.Thinking) }
            8 -> { preview.setTimer(null); preview.setMedia(null); preview.setAi(AiState.Reply("Blinding Lights came out in November 2019 and spent a record 90 weeks on the Billboard Hot 100.", false), 2600) }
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
