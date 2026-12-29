package com.umitaltintas.fisilti

import android.content.Context
import android.os.Handler
import android.os.Looper
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import java.io.File
import java.io.IOException
import java.net.HttpURLConnection
import java.net.URL
import java.security.MessageDigest
import kotlin.concurrent.thread

/** What writes the final text of a dictation. */
enum class SpeechModel(
    val id: String,
    val title: String,
    val about: Int,
    /** OpenRouter's name for it: the recording leaves the phone. */
    val cloud: String? = null,
    val files: RemoteFiles? = null,
) {
    /** Comes with the app, and shows the words while speaking for all others. */
    TINYASR("tinyasr", "TinyASR", R.string.model_tinyasr),
    MIHU("mihu", "mihu Turkish STT", R.string.model_mihu, files = MIHU_FILES),
    MAI("mai", "MAI-Transcribe 2", R.string.model_mai, cloud = "microsoft/mai-transcribe-2"),
    GEMINI("gemini", "Gemini 3.5 Transcribe", R.string.model_gemini, cloud = "google/gemini-3.5-transcribe");

    companion object {
        fun of(id: String?) = entries.find { it.id == id } ?: TINYASR
    }
}

class RemoteFile(val name: String, val size: Long, val sha256: String)
class RemoteFiles(val base: String, val files: List<RemoteFile>) {
    val size = files.sumOf { it.size }
}

/** The files the desktop app uses too (managers/model/multi_file.rs). The
 * licence has to stay next to the model. */
private val MIHU_FILES = RemoteFiles(
    "https://huggingface.co/mihuai/turkish-stt-66m-v2/resolve/e93f4b6269d2b13329e0c031c9fdb6d1f2b29e7a",
    listOf(
        RemoteFile("LICENSE", 4_130, "551e083575847adf8be6217ead3f305b7433f0f4c0360c972d66294312659a0e"),
        RemoteFile("tokens.txt", 4_236, "fc8914b269d37890a06052c7e63cb096e80edf66e63eb73d3409b05e13267f75"),
        RemoteFile("decoder.int8.onnx", 540_688, "9aabfabc289ce9ae738c1a0d77b7105d26678e75651bf9b696f52d6eb2e33a51"),
        RemoteFile("joiner.int8.onnx", 259_417, "ce373faa5d418a66f853406282a247c352e03f00c4d24a8a60bc73e310066757"),
        RemoteFile("encoder.int8.onnx", 70_489_381, "bb045300f990cd17216f21213069e40e494d9f997b39276efdc74df5a0c25ea5"),
    ),
)

/** Models that run on the phone and are not part of the app. */
object OtherEngine {
    init {
        System.loadLibrary("fisilti")
    }

    @JvmStatic
    external fun load(folder: String)

    @JvmStatic
    external fun unload()

    @JvmStatic
    external fun transcribe(samples: FloatArray, length: Int, terms: String): String

    /** The terms as they are spelled, in a text that came from elsewhere. */
    @JvmStatic
    external fun correct(text: String, terms: String): String
}

/** Which model is in use and which are on the phone. */
class Models(context: Context) {
    private val app = context.applicationContext
    private val store = app.getSharedPreferences("settings", Context.MODE_PRIVATE)

    var chosen: SpeechModel
        get() = SpeechModel.of(store.getString("model", null))
        set(value) = store.edit().putString("model", value.id).apply()

    fun folder(model: SpeechModel) = File(app.noBackupFilesDir, "models/${model.id}")

    fun isHere(model: SpeechModel) = model.files == null || folder(model).isDirectory

    fun delete(model: SpeechModel) {
        EngineThread.post { OtherEngine.unload() }
        folder(model).deleteRecursively()
        if (chosen == model) chosen = SpeechModel.TINYASR
    }

    /** Fetches the files one after another; the folder gets its name only when
     * every one has the right checksum. */
    fun download(model: SpeechModel) {
        val remote = model.files ?: return
        if (model in Downloads.running) return
        Downloads.failed = null
        Downloads.running[model] = 0f
        val main = Handler(Looper.getMainLooper())
        thread(name = "download") {
            val part = File(folder(model).path + ".part")
            val error = try {
                part.mkdirs()
                var done = 0L
                for (file in remote.files) {
                    val target = File(part, file.name)
                    if (!target.exists() || digest(target) != file.sha256) {
                        fetch("${remote.base}/${file.name}", target) { bytes ->
                            val share = (done + bytes).toFloat() / remote.size
                            main.post { Downloads.running[model] = share }
                        }
                        if (digest(target) != file.sha256) {
                            target.delete()
                            throw IOException("${file.name} does not match its checksum")
                        }
                    }
                    done += file.size
                }
                if (!part.renameTo(folder(model))) throw IOException("cannot rename")
                null
            } catch (error: IOException) {
                error
            }
            main.post {
                Downloads.running.remove(model)
                if (error == null) chosen = model else Downloads.failed = model
                Downloads.changes++
            }
        }
    }

    private fun fetch(url: String, target: File, progress: (Long) -> Unit) {
        val connection = URL(url).openConnection() as HttpURLConnection
        connection.connectTimeout = 15_000
        connection.readTimeout = 30_000
        try {
            if (connection.responseCode != 200) throw IOException("HTTP ${connection.responseCode}")
            connection.inputStream.use { input ->
                target.outputStream().use { output ->
                    val block = ByteArray(1 shl 16)
                    var bytes = 0L
                    var told = 0L
                    while (true) {
                        val read = input.read(block)
                        if (read < 0) break
                        output.write(block, 0, read)
                        bytes += read
                        if (bytes - told > 500_000) {
                            told = bytes
                            progress(bytes)
                        }
                    }
                }
            }
        } finally {
            connection.disconnect()
        }
    }

    private fun digest(file: File): String {
        val sha = MessageDigest.getInstance("SHA-256")
        file.inputStream().use { input ->
            val block = ByteArray(1 shl 16)
            while (true) {
                val read = input.read(block)
                if (read < 0) break
                sha.update(block, 0, read)
            }
        }
        return sha.digest().joinToString("") { "%02x".format(it) }
    }
}

/** Downloads go on while the screen is closed, so their state lives here. */
object Downloads {
    val running = mutableStateMapOf<SpeechModel, Float>()
    var failed by mutableStateOf<SpeechModel?>(null)

    /** Counts up when one ends. */
    var changes by mutableStateOf(0)
}
