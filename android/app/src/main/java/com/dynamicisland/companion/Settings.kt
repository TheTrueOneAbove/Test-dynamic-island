package com.dynamicisland.companion

import android.content.Context
import android.content.SharedPreferences
import android.graphics.Color

class Theme(val name: String, val top: Int, val bot: Int, val accent: Int, val accent2: Int)

object Themes {
    private fun t(n: String, a: String, b: String, c: String, d: String) =
        Theme(n, Color.parseColor(a), Color.parseColor(b), Color.parseColor(c), Color.parseColor(d))

    // Same palette as the Windows app.
    val all = listOf(
        t("Classic", "#000000", "#0B0B0D", "#FFFFFF", "#9AA0A8"),
        t("Aurora", "#0B0820", "#16102E", "#8B7BFF", "#3DE0D0"),
        t("Sunset", "#1A0B0B", "#2A1210", "#FF7A45", "#FF3D81"),
        t("Ocean", "#040B18", "#071A30", "#38BDF8", "#2563EB"),
        t("Mint", "#04120D", "#08201A", "#34D399", "#A3E635"),
        t("Rose", "#170811", "#26101E", "#FB7185", "#F0ABFC"),
        t("Graphite", "#101113", "#1B1D20", "#CBD5E1", "#64748B"),
    )

    fun byName(n: String) = all.firstOrNull { it.name == n } ?: all[1]
}

class Settings(ctx: Context) {
    val sp: SharedPreferences = ctx.getSharedPreferences("island", Context.MODE_PRIVATE)

    private fun b(k: String, d: Boolean) = sp.getBoolean(k, d)
    private fun setB(k: String, v: Boolean) = sp.edit().putBoolean(k, v).apply()
    private fun s(k: String, d: String) = sp.getString(k, d) ?: d
    private fun setS(k: String, v: String) = sp.edit().putString(k, v).apply()

    var notch: Boolean get() = b("notch", false); set(v) = setB("notch", v)
    var oled: Boolean get() = b("oled", false); set(v) = setB("oled", v)
    var dynamicAccent: Boolean get() = b("dyn", true); set(v) = setB("dyn", v)
    var idleVisible: Boolean get() = b("idle", true); set(v) = setB("idle", v)
    var hideLandscape: Boolean get() = b("hidel", true); set(v) = setB("hidel", v)
    var reduceMotion: Boolean get() = b("reduce", false); set(v) = setB("reduce", v)
    /** Master switch: the island stays off until it's turned on in the app. */
    var enabled: Boolean get() = b("enabled", false); set(v) = setB("enabled", v)

    // Features
    var featMedia: Boolean get() = b("f_media", true); set(v) = setB("f_media", v)
    var featNotify: Boolean get() = b("f_notify", true); set(v) = setB("f_notify", v)
    var featBattery: Boolean get() = b("f_battery", true); set(v) = setB("f_battery", v)
    var featTimer: Boolean get() = b("f_timer", true); set(v) = setB("f_timer", v)
    var featAssistant: Boolean get() = b("f_assistant", true); set(v) = setB("f_assistant", v)

    /** "solid", "glass" or "liquid". */
    var material: String get() = s("material", "solid"); set(v) = setS("material", v)
    /** The app's look: "frosted" or "oled". */
    var menuStyle: String get() = s("menu_style", "frosted"); set(v) = setS("menu_style", v)
    /** The app's typeface: "modern" or "serif". */
    var menuFont: String get() = s("menu_font", "modern"); set(v) = setS("menu_font", v)

    /** User size multiplier (0.8 – 1.3). */
    var scale: Float get() = sp.getFloat("scale", 1f); set(v) = sp.edit().putFloat("scale", v).apply()
    /** Vertical nudge in dp for devices where auto-placement is off. */
    var offsetY: Int get() = sp.getInt("offy", 0); set(v) = sp.edit().putInt("offy", v).apply()
    var theme: String get() = s("theme", "Aurora"); set(v) = setS("theme", v)
    var timerMinutes: Int get() = sp.getInt("timer_min", 25); set(v) = sp.edit().putInt("timer_min", v).apply()

    // Assistant
    var provider: String get() = s("provider", "anthropic"); set(v) = setS("provider", v)
    var showReplies: Boolean get() = b("ai_island", true); set(v) = setB("ai_island", v)
    /** Pull the island down (or tap it when idle) to ask. */
    var pullDown: Boolean get() = b("pull_down", true); set(v) = setB("pull_down", v)
    /** Read replies aloud with the phone's text-to-speech voice. */
    var speak: Boolean get() = b("speak", false); set(v) = setB("speak", v)

    fun keyFor(p: String): String? = sp.getString("key_$p", null)?.let { Secret.unprotect(it) }?.takeIf { it.isNotBlank() }
    fun hasKey(p: String) = sp.contains("key_$p")
    fun setKey(p: String, k: String): Boolean {
        val enc = Secret.protect(k.trim()) ?: return false
        sp.edit().putString("key_$p", enc).apply()
        return true
    }
    fun removeKey(p: String) = sp.edit().remove("key_$p").apply()
    fun modelFor(p: String): String = s("model_$p", Ai.provider(p)?.defaultModel ?: "")
    fun setModel(p: String, m: String) = setS("model_$p", m)

    /** Theme with OLED rules applied: true black, dimmer accents. */
    fun effectiveTheme(): Theme {
        val t = Themes.byName(theme)
        if (!oled) return t
        fun dim(c: Int, k: Float) = Color.rgb((Color.red(c) * k).toInt(), (Color.green(c) * k).toInt(), (Color.blue(c) * k).toInt())
        return Theme(t.name, Color.BLACK, Color.BLACK, dim(t.accent, 0.8f), dim(t.accent2, 0.7f))
    }
}
