package com.umitaltintas.fisilti

import android.content.Context
import android.os.Handler
import android.os.Looper
import android.util.Log
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.setValue
import org.json.JSONException
import org.json.JSONObject
import java.io.IOException
import java.net.HttpURLConnection
import java.net.URL
import kotlin.concurrent.thread

class Update(val version: String, val url: String)

/**
 * Whether the site offers a newer version. An app that did not come from a
 * store hears of it nowhere else. A plain file is read once a day at most;
 * nothing typed or said is sent, nor what phone it is.
 */
object Updates {
    private const val PAGE = "https://umitaltintas.github.io/fisilti/android.json"

    /** The only place an update may come from. */
    private const val RELEASES = "https://github.com/umitaltintas/fisilti/releases/download/"
    private const val DAY = 24 * 60 * 60 * 1000L
    private const val HOUR = 60 * 60 * 1000L

    /** Counts up when a check has found something out. */
    var changes by mutableIntStateOf(0)
        private set

    @Volatile
    private var running = false

    private fun store(context: Context) = context.getSharedPreferences("updates", Context.MODE_PRIVATE)

    fun available(context: Context): Update? {
        if (!Settings(context).updates) return null
        val store = store(context)
        val version = store.getString("version", null) ?: return null
        val url = store.getString("url", null) ?: return null
        return Update(version, url).takeIf { isNewer(version, BuildConfig.VERSION_NAME) }
    }

    /** Looks when the last look is a day old, or an hour after one that did
     * not work. */
    fun check(context: Context) {
        if (running || !Settings(context).updates) return
        val app = context.applicationContext
        val store = store(app)
        // Also when the clock was set back.
        if (System.currentTimeMillis() - store.getLong("next", 0) in -DAY..<0) return
        running = true
        thread(name = "update") {
            val next = try {
                val found = read()
                store.edit().putString("version", found.version).putString("url", found.url).apply()
                DAY
            } catch (error: IOException) {
                Log.i("Fisilti", "update: ${error.javaClass.simpleName}")
                HOUR
            }
            store.edit().putLong("next", System.currentTimeMillis() + next).apply()
            running = false
            Handler(Looper.getMainLooper()).post { changes++ }
        }
    }

    /** The user turned it on or off. */
    fun changed(context: Context) {
        check(context)
        changes++
    }

    private fun read(): Update {
        val connection = connect(PAGE)
        connection.connectTimeout = 10_000
        connection.readTimeout = 10_000
        try {
            if (connection.responseCode != 200) throw IOException("HTTP ${connection.responseCode}")
            val reply = JSONObject(connection.inputStream.use { it.readBytes() }.decodeToString())
            val url = reply.getString("url")
            if (!url.startsWith(RELEASES)) throw IOException("not one of our releases")
            return Update(reply.getString("version"), url)
        } catch (error: JSONException) {
            throw IOException(error)
        } finally {
            connection.disconnect()
        }
    }

    /** "0.10.0" is newer than "0.9.1". */
    fun isNewer(version: String, than: String): Boolean {
        val a = version.split('.').map { it.toIntOrNull() ?: 0 }
        val b = than.split('.').map { it.toIntOrNull() ?: 0 }
        for (i in 0 until maxOf(a.size, b.size)) {
            val difference = a.getOrElse(i) { 0 } - b.getOrElse(i) { 0 }
            if (difference != 0) return difference > 0
        }
        return false
    }
}

/** Without a name of its own, Android would tell every server the phone's
 * model and version. */
fun connect(url: String) = (URL(url).openConnection() as HttpURLConnection).apply {
    setRequestProperty("User-Agent", "Fisilti")
}
