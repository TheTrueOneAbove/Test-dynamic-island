package com.dynamicisland.companion

import android.app.Activity
import android.content.ComponentName
import android.content.Intent
import android.graphics.Color
import android.graphics.drawable.GradientDrawable
import android.net.Uri
import android.os.Bundle
import android.provider.Settings as AndroidSettings
import android.service.notification.NotificationListenerService
import android.view.Gravity
import android.view.View
import android.widget.*

/** Setup + style picker. Plain framework Views – no AndroidX – to stay tiny. */
class MainActivity : Activity() {
    private lateinit var st: Settings
    private lateinit var status: TextView

    private fun dp(v: Int) = (v * resources.displayMetrics.density).toInt()

    override fun onCreate(b: Bundle?) {
        super.onCreate(b)
        st = Settings(this)
        window.statusBarColor = Color.BLACK
        window.navigationBarColor = Color.BLACK
        val root = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL; setPadding(dp(20), dp(28), dp(20), dp(28)) }
        val scroll = ScrollView(this).apply { setBackgroundColor(Color.BLACK); addView(root) }
        setContentView(scroll)

        fun label(t: String, size: Float = 14f, color: Int = Color.LTGRAY, bold: Boolean = false) = TextView(this).apply {
            text = t; textSize = size; setTextColor(color); if (bold) setTypeface(typeface, android.graphics.Typeface.BOLD)
            setPadding(0, dp(8), 0, dp(4))
        }
        fun button(t: String, onClick: () -> Unit) = Button(this).apply { text = t; isAllCaps = false; setOnClickListener { onClick() } }

        root.addView(label("Dynamic Island", 28f, Color.WHITE, true))
        root.addView(label("Companion for your phone: media, videos, calls and notifications in an animated island over your camera cut-out.", 14f))
        status = label("", 14f, Color.rgb(160, 160, 255))
        root.addView(status)

        root.addView(button("1. Allow display over other apps") {
            startActivity(Intent(AndroidSettings.ACTION_MANAGE_OVERLAY_PERMISSION, Uri.parse("package:$packageName")))
        })
        root.addView(button("2. Allow notification access") {
            startActivity(Intent(AndroidSettings.ACTION_NOTIFICATION_LISTENER_SETTINGS))
        })

        root.addView(label("Style", 18f, Color.WHITE, true))
        val shape = RadioGroup(this).apply { orientation = RadioGroup.HORIZONTAL }
        val pill = RadioButton(this).apply { text = "Pill"; id = 1; setTextColor(Color.WHITE) }
        val notch = RadioButton(this).apply { text = "Notch"; id = 2; setTextColor(Color.WHITE) }
        shape.addView(pill); shape.addView(notch)
        shape.check(if (st.notch) 2 else 1)
        shape.setOnCheckedChangeListener { _, id -> st.notch = id == 2 }
        root.addView(shape)

        fun sw(t: String, get: () -> Boolean, set: (Boolean) -> Unit) = Switch(this).apply {
            text = t; setTextColor(Color.WHITE); isChecked = get(); setOnCheckedChangeListener { _, v -> set(v) }; setPadding(0, dp(8), 0, dp(8))
        }
        root.addView(sw("OLED mode (true black, no glow)", { st.oled }, { st.oled = it }))
        root.addView(sw("Tint with album art / video thumbnail", { st.dynamicAccent }, { st.dynamicAccent = it }))
        root.addView(sw("Show idle pill over the camera", { st.idleVisible }, { st.idleVisible = it }))
        root.addView(sw("Hide in landscape (fullscreen video)", { st.hideLandscape }, { st.hideLandscape = it }))

        root.addView(label("Color theme", 18f, Color.WHITE, true))
        val row = LinearLayout(this).apply { orientation = LinearLayout.HORIZONTAL; gravity = Gravity.CENTER_VERTICAL }
        val chips = mutableListOf<Pair<Theme, View>>()
        fun refreshChips() = chips.forEach { (t, v) ->
            (v.background as GradientDrawable).setStroke(dp(if (t.name == st.theme) 3 else 1), if (t.name == st.theme) Color.WHITE else Color.DKGRAY)
        }
        for (t in Themes.all) {
            val chip = View(this)
            chip.background = GradientDrawable(GradientDrawable.Orientation.TL_BR, intArrayOf(t.accent, t.accent2)).apply { setShape(GradientDrawable.OVAL) }
            chip.layoutParams = LinearLayout.LayoutParams(dp(38), dp(38)).apply { setMargins(0, dp(6), dp(10), dp(6)) }
            chip.setOnClickListener { st.theme = t.name; refreshChips() }
            chips.add(t to chip); row.addView(chip)
        }
        refreshChips()
        root.addView(HorizontalScrollView(this).apply { addView(row) })

        root.addView(button("Preview") {
            val s = IslandService.instance
            if (s != null) s.preview() else {
                NotificationListenerService.requestRebind(ComponentName(this, IslandService::class.java))
                Toast.makeText(this, "Grant both permissions first, then tap Preview again.", Toast.LENGTH_LONG).show()
            }
        })
        root.addView(label("Tip: media shows up automatically for any app with a media notification (YouTube, Spotify, Netflix…). Tap the island to expand it.", 13f, Color.GRAY))
    }

    override fun onResume() {
        super.onResume()
        val overlay = AndroidSettings.canDrawOverlays(this)
        val listener = AndroidSettings.Secure.getString(contentResolver, "enabled_notification_listeners")?.contains(packageName) == true
        status.text = "Overlay permission: ${if (overlay) "✓" else "needed"}\nNotification access: ${if (listener) "✓" else "needed"}"
        if (overlay && listener) NotificationListenerService.requestRebind(ComponentName(this, IslandService::class.java))
    }
}
