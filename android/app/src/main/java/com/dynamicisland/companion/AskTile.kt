package com.dynamicisland.companion

import android.app.PendingIntent
import android.content.Intent
import android.os.Build
import android.service.quicksettings.Tile
import android.service.quicksettings.TileService

/**
 * "Ask Claude" in Quick Settings: swipe down from the top of the screen and tap it to open the
 * question box. (Apps can't receive touches inside the status bar, so this is Android's
 * pull-down-to-ask.)
 */
class AskTile : TileService() {
    override fun onStartListening() {
        qsTile?.apply {
            state = if (Island.running) Tile.STATE_ACTIVE else Tile.STATE_INACTIVE
            label = "Ask Claude"
            if (Build.VERSION.SDK_INT >= 29) subtitle = if (Island.running) "Type a question" else "Island is off"
            updateTile()
        }
    }

    override fun onClick() {
        val i = Intent(this, if (Island.running) AskActivity::class.java else MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        if (Island.running) Island.setTyping("")
        if (Build.VERSION.SDK_INT >= 34) {
            startActivityAndCollapse(PendingIntent.getActivity(this, 1, i, PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT))
        } else {
            @Suppress("DEPRECATION")
            startActivityAndCollapse(i)
        }
    }
}
