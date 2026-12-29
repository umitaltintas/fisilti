package com.umitaltintas.fisilti

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import org.json.JSONArray
import org.json.JSONObject
import java.io.IOException
import java.net.HttpURLConnection
import java.net.URL
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.security.GeneralSecurityException
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/** The user's OpenRouter key, encrypted with a key that never leaves the
 * phone's own key store. */
class CloudKey(context: Context) {
    private val store = context.getSharedPreferences("cloud", Context.MODE_PRIVATE)

    val exists get() = store.contains("key")

    fun read(): String? {
        val kept = store.getString("key", null) ?: return null
        val bytes = Base64.decode(kept, Base64.NO_WRAP)
        return try {
            val cipher = Cipher.getInstance(CIPHER)
            cipher.init(Cipher.DECRYPT_MODE, secret(), GCMParameterSpec(128, bytes, 0, 12))
            String(cipher.doFinal(bytes, 12, bytes.size - 12))
        } catch (_: GeneralSecurityException) {
            // Moved from another phone; it has to be entered again.
            null
        }
    }

    fun write(key: String) {
        if (key.isBlank()) return store.edit().remove("key").apply()
        val cipher = Cipher.getInstance(CIPHER)
        cipher.init(Cipher.ENCRYPT_MODE, secret())
        val bytes = cipher.iv + cipher.doFinal(key.trim().toByteArray())
        store.edit().putString("key", Base64.encodeToString(bytes, Base64.NO_WRAP)).apply()
    }

    private fun secret(): SecretKey {
        val keys = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
        (keys.getKey(ALIAS, null) as? SecretKey)?.let { return it }
        val purposes = KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT
        return KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore").run {
            init(
                KeyGenParameterSpec.Builder(ALIAS, purposes)
                    .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                    .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                    .build()
            )
            generateKey()
        }
    }

    private companion object {
        const val CIPHER = "AES/GCM/NoPadding"
        const val ALIAS = "cloud"
    }
}

/** Speech recognition through OpenRouter, as in the desktop app
 * (cloud_transcription.rs). */
object Cloud {
    /** Blocks. The recording is sent as a WAV file. */
    fun transcribe(key: String, model: String, samples: FloatArray, length: Int, terms: String): String {
        val body = JSONObject()
            .put("model", model)
            .put("language", "tr")
            .put(
                "input_audio",
                JSONObject().put("format", "wav")
                    .put("data", Base64.encodeToString(wav(samples, length), Base64.NO_WRAP))
            )
        val words = terms.lines().filter { it.isNotBlank() && it.length <= 100 }.take(1000)
        if (words.isNotEmpty()) body.put("keyterms", JSONArray(words))

        val connection = URL("https://openrouter.ai/api/v1/audio/transcriptions")
            .openConnection() as HttpURLConnection
        try {
            connection.connectTimeout = 5_000
            connection.readTimeout = 20_000
            connection.requestMethod = "POST"
            connection.doOutput = true
            connection.setRequestProperty("Authorization", "Bearer $key")
            connection.setRequestProperty("Content-Type", "application/json")
            connection.outputStream.use { it.write(body.toString().toByteArray()) }
            if (connection.responseCode != 200) throw IOException("HTTP ${connection.responseCode}")
            val reply = connection.inputStream.use { it.readBytes() }.decodeToString()
            return JSONObject(reply).optString("text").trim()
        } catch (error: org.json.JSONException) {
            throw IOException(error)
        } finally {
            connection.disconnect()
        }
    }

    private fun wav(samples: FloatArray, length: Int): ByteArray {
        val rate = 16_000
        val out = ByteBuffer.allocate(44 + length * 2).order(ByteOrder.LITTLE_ENDIAN)
        out.put("RIFF".toByteArray()).putInt(36 + length * 2).put("WAVEfmt ".toByteArray())
        out.putInt(16).putShort(1).putShort(1).putInt(rate).putInt(rate * 2).putShort(2).putShort(16)
        out.put("data".toByteArray()).putInt(length * 2)
        for (i in 0 until length) out.putShort((samples[i] * 32767).toInt().coerceIn(-32768, 32767).toShort())
        return out.array()
    }
}
