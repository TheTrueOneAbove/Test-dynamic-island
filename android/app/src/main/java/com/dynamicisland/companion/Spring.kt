package com.dynamicisland.companion

/**
 * Spring described like iOS: `response` (seconds per cycle) and `damping` (1 = critically damped,
 * no overshoot; below 1 a little overshoot). Same presets as the Windows island.
 */
class Preset(val response: Float, val damping: Float) {
    val k: Float get() = (2f * Math.PI.toFloat() / response).let { it * it }
    val c: Float get() = 4f * Math.PI.toFloat() * damping / response
}

object Presets {
    /** Island grows: quick, with a small, lively overshoot. */
    val EXPAND = Preset(0.46f, 0.72f)
    /** Island shrinks: snappy, no wobble. */
    val COLLAPSE = Preset(0.38f, 0.94f)
    /** Same-size content swaps. */
    val SWAP = Preset(0.34f, 0.86f)
    /** Content and colour fades. */
    val CONTENT = Preset(0.26f, 1f)
    /** Press feedback. */
    val PRESS = Preset(0.22f, 1f)
    /** Reduced motion: no overshoot anywhere. */
    val CALM = Preset(0.30f, 1f)
}

class Spring(var x: Float = 0f, var preset: Preset = Presets.CONTENT) {
    var v = 0f
    var target = x

    fun step(dt: Float) {
        val k = preset.k
        val c = preset.c
        var left = minOf(dt, 0.05f)
        while (left > 0f) {
            val h = minOf(left, 1f / 240f)
            v += (k * (target - x) - c * v) * h
            x += v * h
            left -= h
        }
    }

    fun settled(eps: Float) = Math.abs(target - x) < eps && Math.abs(v) < eps * 4

    fun set(t: Float, p: Preset) { target = t; preset = p }

    fun snap(t: Float) { x = t; target = t; v = 0f }

    fun finish() {
        x = target
        v = 0f
    }
}
