package com.dynamicisland.companion

/** Slightly under-damped spring so the island has a little bounce. */
class Spring(var x: Float = 0f) {
    var v = 0f
    var target = x

    fun step(dt: Float, k: Float = 300f, c: Float = 26f) {
        var left = minOf(dt, 0.05f)
        while (left > 0f) {
            val h = minOf(left, 1f / 240f)
            v += (k * (target - x) - c * v) * h
            x += v * h
            left -= h
        }
    }

    fun settled(eps: Float) = Math.abs(target - x) < eps && Math.abs(v) < eps * 2

    fun finish() {
        x = target
        v = 0f
    }
}
