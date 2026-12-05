package com.dynamicisland.companion

import android.content.Context
import android.speech.tts.TextToSpeech

/**
 * Reads replies aloud with the phone's own text-to-speech engine. Prefers the engine's
 * best-quality on-device voice for the current language (neural voices on most phones).
 */
object Speech {
    private var tts: TextToSpeech? = null
    private var ready = false
    private var pending: String? = null

    fun say(ctx: Context, text: String) {
        val t = tts
        if (t == null) {
            pending = text
            tts = TextToSpeech(ctx.applicationContext) { status ->
                ready = status == TextToSpeech.SUCCESS
                if (ready) {
                    pickVoice()
                    pending?.let { speakNow(it) }
                }
                pending = null
            }
            return
        }
        if (ready) speakNow(text) else pending = text
    }

    private fun pickVoice() {
        val t = tts ?: return
        runCatching {
            val lang = java.util.Locale.getDefault().language
            val best = t.voices?.filter { it.locale.language == lang && !it.isNetworkConnectionRequired && TextToSpeech.Engine.KEY_FEATURE_NOT_INSTALLED !in it.features }
                ?.maxByOrNull { it.quality * 10 - it.latency }
            if (best != null) t.voice = best
            t.setSpeechRate(1.02f)
        }
    }

    private fun speakNow(text: String) {
        tts?.speak(text, TextToSpeech.QUEUE_FLUSH, null, "reply")
    }

    fun stop() {
        pending = null
        tts?.stop()
    }
}
