package com.dynamicisland.companion

import android.os.Handler
import android.os.Looper
import org.json.JSONArray
import org.json.JSONObject
import java.net.HttpURLConnection
import java.net.URL
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale

/**
 * "Claude the Second": the same assistant as the Windows island. Talks to the Anthropic
 * Messages API or to OpenAI-compatible providers with the user's own key (encrypted with the
 * Android Keystore, see [Secret]). No SDKs: plain HttpURLConnection on a worker thread.
 */
object Ai {
    const val NAME = "Claude the Second"

    class Provider(
        val id: String, val name: String, val host: String, val prefix: String,
        val anthropic: Boolean, val defaultModel: String, val keyUrl: String,
    )

    val providers = listOf(
        Provider("anthropic", "Anthropic (Claude)", "api.anthropic.com", "/v1", true, "claude-opus-5-5", "console.anthropic.com"),
        Provider("openai", "OpenAI", "api.openai.com", "/v1", false, "", "platform.openai.com/api-keys"),
        Provider("openrouter", "OpenRouter", "openrouter.ai", "/api/v1", false, "", "openrouter.ai/keys"),
        Provider("gemini", "Google Gemini", "generativelanguage.googleapis.com", "/v1beta/openai", false, "", "aistudio.google.com/apikey"),
        Provider("groq", "Groq", "api.groq.com", "/openai/v1", false, "", "console.groq.com/keys"),
        Provider("mistral", "Mistral", "api.mistral.ai", "/v1", false, "", "console.mistral.ai/api-keys"),
        Provider("xai", "xAI (Grok)", "api.x.ai", "/v1", false, "", "console.x.ai"),
        Provider("deepseek", "DeepSeek", "api.deepseek.com", "", false, "", "platform.deepseek.com/api_keys"),
    )

    fun provider(id: String) = providers.firstOrNull { it.id == id }

    class Turn(val user: Boolean, val text: String)

    /** The running conversation (last few turns), shared by the island and the app. */
    val history = ArrayList<Turn>()

    private val main = Handler(Looper.getMainLooper())

    private fun systemPrompt(): String {
        val now = SimpleDateFormat("yyyy-MM-dd HH:mm", Locale.US).format(Date())
        return "You are $NAME, a built-in assistant that lives in a Dynamic Island overlay at the top of the user's Android phone. " +
            "Your replies appear in a small card (and may be read aloud), so be warm, direct and brief: 1-3 short sentences, under 60 words, " +
            "plain text only (no markdown, no lists, no emoji) unless the user explicitly asks for more. " +
            "You cannot control the phone; if asked to do something you cannot do, say so in one sentence. Local time: $now."
    }

    /** Asks with [question] appended to [history]; [done] runs on the main thread. */
    fun ask(st: Settings, question: String, done: (Result<String>) -> Unit) {
        val p = provider(st.provider)
        val key = st.keyFor(st.provider)
        if (p == null || key == null) {
            done(Result.failure(Exception("Add your ${p?.name ?: "AI"} API key in the Dynamic Island app.")))
            return
        }
        val model = st.modelFor(p.id)
        history.add(Turn(true, question))
        while (history.size > 12 || (history.isNotEmpty() && !history.first().user)) history.removeAt(0)
        val turns = history.toList()
        Thread {
            val r = runCatching { if (p.anthropic) anthropic(p, key, model, turns) else openai(p, key, model, turns) }
            main.post {
                r.onSuccess { history.add(Turn(false, it)) }
                    .onFailure { if (history.lastOrNull()?.user == true) history.removeAt(history.size - 1) }
                done(r)
            }
        }.apply { name = "assistant" }.start()
    }

    /** Lists model ids (validates the key without spending tokens). */
    fun listModels(st: Settings, id: String, done: (Result<List<String>>) -> Unit) {
        val p = provider(id) ?: return
        val key = st.keyFor(id) ?: return done(Result.failure(Exception("No key")))
        Thread {
            val r = runCatching {
                val (code, body) = request("GET", "https://${p.host}${p.prefix}/models", auth(p, key), null)
                val v = runCatching { JSONObject(body) }.getOrNull()
                if (code != 200) throw Exception(httpError(code, v, p))
                parseModels(v)
            }
            main.post { done(r) }
        }.start()
    }

    fun parseModels(v: JSONObject?): List<String> {
        val a = v?.optJSONArray("data") ?: return emptyList()
        return (0 until a.length()).mapNotNull { a.optJSONObject(it)?.optString("id")?.removePrefix("models/")?.takeIf { s -> s.isNotEmpty() } }.distinct().sorted()
    }

    private fun auth(p: Provider, key: String): Map<String, String> =
        if (p.anthropic) mapOf("anthropic-version" to "2023-06-01", "x-api-key" to key)
        else mapOf("Authorization" to "Bearer $key") + (if (p.id == "openrouter") mapOf("X-Title" to "Dynamic Island") else emptyMap())

    private fun httpError(code: Int, v: JSONObject?, p: Provider): String {
        val m = v?.optJSONObject("error")?.optString("message")?.takeIf { it.isNotEmpty() } ?: v?.optString("message")?.takeIf { it.isNotEmpty() }
        return when (code) {
            401, 403 -> "${p.name} rejected the key (HTTP $code). Check it in the app."
            429 -> "Rate limited — try again in a moment."
            else -> "${m ?: "Request failed"} (HTTP $code)"
        }
    }

    private fun messages(turns: List<Turn>) = JSONArray().apply {
        for (t in turns) put(JSONObject().put("role", if (t.user) "user" else "assistant").put("content", t.text))
    }

    private fun anthropic(p: Provider, key: String, model: String, turns: List<Turn>): String {
        val body = JSONObject()
            .put("model", model)
            .put("max_tokens", 4096) // thinking counts against this; replies stay short via the system prompt
            .put("system", systemPrompt())
            .put("output_config", JSONObject().put("effort", "low"))
            .put("messages", messages(turns))
        val headers = HashMap(auth(p, key))
        // Refusals on these models can be rerouted server-side to a model that can answer.
        if (model in setOf("claude-opus-5-5", "claude-opus-5", "claude-fable-5-2", "claude-fable-5-1", "claude-sonnet-5-5")) {
            body.put("fallbacks", "default")
            headers["anthropic-beta"] = "server-side-fallback-2026-07-01"
        }
        val (code, raw) = request("POST", "https://${p.host}/v1/messages", headers, body.toString())
        val v = runCatching { JSONObject(raw) }.getOrNull() ?: throw Exception("Unexpected response (HTTP $code)")
        if (code != 200) throw Exception(httpError(code, v, p))
        if (v.optString("stop_reason") == "refusal") throw Exception("I can't help with that one.")
        val content = v.optJSONArray("content") ?: JSONArray()
        val text = (0 until content.length()).mapNotNull { content.optJSONObject(it) }
            .filter { it.optString("type") == "text" }.joinToString("") { it.optString("text") }.trim()
        if (text.isEmpty()) throw Exception(if (v.optString("stop_reason") == "max_tokens") "I ran out of room while thinking — try again or ask more simply." else "(no reply)")
        return text
    }

    private fun openai(p: Provider, key: String, model: String, turns: List<Turn>): String {
        if (model.isBlank()) throw Exception("Pick a ${p.name} model in the app (Assistant → Test key).")
        val msgs = JSONArray().put(JSONObject().put("role", "system").put("content", systemPrompt()))
        val m = messages(turns)
        for (i in 0 until m.length()) msgs.put(m.get(i))
        val body = JSONObject().put("model", model).put("messages", msgs)
        val (code, raw) = request("POST", "https://${p.host}${p.prefix}/chat/completions", auth(p, key), body.toString())
        val v = runCatching { JSONObject(raw) }.getOrNull() ?: throw Exception("Unexpected response (HTTP $code)")
        if (code != 200) throw Exception(httpError(code, v, p))
        val text = parseOpenAiReply(v)
        if (text.isEmpty()) throw Exception("(no reply)")
        return text
    }

    fun parseOpenAiReply(v: JSONObject): String {
        val c = v.optJSONArray("choices")?.optJSONObject(0)?.optJSONObject("message")?.opt("content")
        return when (c) {
            is String -> c
            is JSONArray -> (0 until c.length()).joinToString("") { c.optJSONObject(it)?.optString("text") ?: "" }
            else -> ""
        }.trim()
    }

    private fun request(method: String, url: String, headers: Map<String, String>, body: String?): Pair<Int, String> {
        val c = URL(url).openConnection() as HttpURLConnection
        try {
            c.requestMethod = method
            c.connectTimeout = 10_000
            c.readTimeout = 90_000
            headers.forEach { (k, v) -> c.setRequestProperty(k, v) }
            if (body != null) {
                c.doOutput = true
                c.setRequestProperty("content-type", "application/json")
                c.outputStream.use { it.write(body.toByteArray(Charsets.UTF_8)) }
            }
            val code = c.responseCode
            val stream = if (code in 200..299) c.inputStream else c.errorStream
            val text = stream?.bufferedReader()?.use { it.readText() } ?: ""
            return code to text
        } catch (e: java.io.IOException) {
            throw Exception("No internet connection")
        } finally {
            c.disconnect()
        }
    }
}
