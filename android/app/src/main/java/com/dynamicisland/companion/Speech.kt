package com.dynamicisland.companion

import android.content.Context
import android.media.AudioAttributes
import android.media.AudioFormat
import android.media.AudioTrack
import android.util.Base64
import org.json.JSONObject
import java.net.HttpURLConnection
import java.net.URL
import android.speech.tts.TextToSpeech

/**
 * Reads replies aloud with the phone's own text-to-speech engine. Prefers the engine's
 * best-quality on-device voice for the current language (neural voices on most phones).
 */
object Speech {
    private var tts: TextToSpeech? = null
    private var ready = false
    private var pending: String? = null

    @Volatile private var gen = 0
    private var track: AudioTrack? = null

    /** Speaks with Google's neural voice when a Gemini key is set, else the phone's own voice. */
    fun say(ctx: Context, text: String, geminiKey: String? = null) {
        val id = ++gen
        if (geminiKey != null) {
            Thread {
                val pcm = runCatching { googlePcm(geminiKey, text) }.getOrNull()
                if (id != gen) return@Thread
                if (pcm != null) play(pcm, id) else android.os.Handler(android.os.Looper.getMainLooper()).post { if (id == gen) system(ctx, text) }
            }.apply { name = "speech" }.start()
            return
        }
        system(ctx, text)
    }

    private fun googlePcm(key: String, text: String): ByteArray? {
        val body = JSONObject()
            .put("contents", org.json.JSONArray().put(JSONObject().put("parts", org.json.JSONArray().put(JSONObject().put("text", "Say in a warm, calm, friendly and clear voice: $text")))))
            .put("generationConfig", JSONObject()
                .put("responseModalities", org.json.JSONArray().put("AUDIO"))
                .put("speechConfig", JSONObject().put("voiceConfig", JSONObject().put("prebuiltVoiceConfig", JSONObject().put("voiceName", "Kore")))))
        val c = URL("https://generativelanguage.googleapis.com/v1beta/models/gemini-2.5-flash-preview-tts:generateContent").openConnection() as HttpURLConnection
        try {
            c.requestMethod = "POST"; c.connectTimeout = 10_000; c.readTimeout = 60_000; c.doOutput = true
            c.setRequestProperty("content-type", "application/json"); c.setRequestProperty("x-goog-api-key", key)
            c.outputStream.use { it.write(body.toString().toByteArray()) }
            if (c.responseCode != 200) return null
            val v = JSONObject(c.inputStream.bufferedReader().use { it.readText() })
            val parts = v.getJSONArray("candidates").getJSONObject(0).getJSONObject("content").getJSONArray("parts")
            val d = (0 until parts.length()).firstNotNullOfOrNull { parts.getJSONObject(it).optJSONObject("inlineData")?.optString("data")?.takeIf { s -> s.isNotEmpty() } } ?: return null
            return Base64.decode(d, Base64.DEFAULT).takeIf { it.size > 44 }
        } finally { c.disconnect() }
    }

    private fun play(pcm: ByteArray, id: Int) {
        val t = AudioTrack.Builder()
            .setAudioAttributes(AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_ASSISTANT).setContentType(AudioAttributes.CONTENT_TYPE_SPEECH).build())
            .setAudioFormat(AudioFormat.Builder().setEncoding(AudioFormat.ENCODING_PCM_16BIT).setSampleRate(24_000).setChannelMask(AudioFormat.CHANNEL_OUT_MONO).build())
            .setBufferSizeInBytes(pcm.size).setTransferMode(AudioTrack.MODE_STATIC).build()
        if (id != gen) { t.release(); return }
        track?.release(); track = t
        t.write(pcm, 0, pcm.size); t.play()
    }

    private fun system(ctx: Context, text: String) {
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
        gen++
        runCatching { track?.stop(); track?.release() }; track = null
        pending = null
        tts?.stop()
    }
}
