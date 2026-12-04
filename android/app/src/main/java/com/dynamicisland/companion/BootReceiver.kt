package com.dynamicisland.companion

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent

/** Restores the island after a reboot or app update if it was turned on. */
class BootReceiver : BroadcastReceiver() {
    override fun onReceive(c: Context, i: Intent) {
        if (Settings(c).enabled && Island.canDraw(c)) runCatching { OverlayService.start(c) }
    }
}
