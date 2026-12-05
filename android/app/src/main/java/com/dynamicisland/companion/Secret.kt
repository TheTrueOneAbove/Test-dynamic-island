package com.dynamicisland.companion

import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/**
 * API keys are encrypted with an AES-GCM key that lives in the Android Keystore (hardware-backed
 * where the phone supports it) and never leaves it. Stored as "ks:" + base64(iv + ciphertext).
 */
object Secret {
    private const val ALIAS = "island_api_keys"

    private fun key(): SecretKey {
        val ks = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
        (ks.getKey(ALIAS, null) as? SecretKey)?.let { return it }
        val g = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore")
        g.init(
            KeyGenParameterSpec.Builder(ALIAS, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                .build()
        )
        return g.generateKey()
    }

    fun protect(plain: String): String? = runCatching {
        val c = Cipher.getInstance("AES/GCM/NoPadding")
        c.init(Cipher.ENCRYPT_MODE, key())
        val out = c.iv + c.doFinal(plain.toByteArray(Charsets.UTF_8))
        "ks:" + Base64.encodeToString(out, Base64.NO_WRAP)
    }.getOrNull()

    fun unprotect(stored: String): String? = runCatching {
        if (!stored.startsWith("ks:")) return null
        val raw = Base64.decode(stored.substring(3), Base64.NO_WRAP)
        val c = Cipher.getInstance("AES/GCM/NoPadding")
        c.init(Cipher.DECRYPT_MODE, key(), GCMParameterSpec(128, raw, 0, 12))
        String(c.doFinal(raw, 12, raw.size - 12), Charsets.UTF_8)
    }.getOrNull()

    /** "sk-ant-…3f9a" style preview of a key. */
    fun mask(k: String): String {
        val t = k.trim()
        if (t.length <= 10) return "•".repeat(t.length)
        return t.take(7) + "…" + t.takeLast(4)
    }
}
