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

    var notch: Boolean
        get() = sp.getBoolean("notch", false)
        set(v) = sp.edit().putBoolean("notch", v).apply()
    var oled: Boolean
        get() = sp.getBoolean("oled", false)
        set(v) = sp.edit().putBoolean("oled", v).apply()
    var dynamicAccent: Boolean
        get() = sp.getBoolean("dyn", true)
        set(v) = sp.edit().putBoolean("dyn", v).apply()
    var idleVisible: Boolean
        get() = sp.getBoolean("idle", true)
        set(v) = sp.edit().putBoolean("idle", v).apply()
    var hideLandscape: Boolean
        get() = sp.getBoolean("hidel", true)
        set(v) = sp.edit().putBoolean("hidel", v).apply()
    var enabled: Boolean
        get() = sp.getBoolean("enabled", false)
        set(v) = sp.edit().putBoolean("enabled", v).apply()
    /** User size multiplier (0.8 – 1.3). */
    var scale: Float
        get() = sp.getFloat("scale", 1f)
        set(v) = sp.edit().putFloat("scale", v).apply()
    /** Vertical nudge in dp for devices where auto-placement is off. */
    var offsetY: Int
        get() = sp.getInt("offy", 0)
        set(v) = sp.edit().putInt("offy", v).apply()
    var theme: String
        get() = sp.getString("theme", "Aurora") ?: "Aurora"
        set(v) = sp.edit().putString("theme", v).apply()

    /** Theme with OLED rules applied: true black, dimmer accents. */
    fun effectiveTheme(): Theme {
        val t = Themes.byName(theme)
        if (!oled) return t
        fun dim(c: Int, k: Float) = Color.rgb((Color.red(c) * k).toInt(), (Color.green(c) * k).toInt(), (Color.blue(c) * k).toInt())
        return Theme(t.name, Color.BLACK, Color.BLACK, dim(t.accent, 0.8f), dim(t.accent2, 0.7f))
    }
}
