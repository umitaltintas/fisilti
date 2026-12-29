package com.umitaltintas.fisilti

import android.content.Context
import android.os.Handler
import android.os.HandlerThread
import android.os.Process
import android.util.Log

/** TinyASR in Rust (android/engine). Call it only through [EngineThread]. */
object Engine {
    init {
        System.loadLibrary("fisilti")
    }

    /** The model files are read straight from the APK, given as ranges in it. */
    @JvmStatic
    external fun load(
        asrFd: Int, asrStart: Long, asrLength: Long,
        vadFd: Int, vadStart: Long, vadLength: Long,
    )

    @JvmStatic
    external fun unload()

    /** Start following speech. [terms] has one term per line. */
    @JvmStatic
    external fun listen(terms: String, lowCpu: Boolean)

    /** "settled\npending" when the text changed. */
    @JvmStatic
    external fun push(samples: FloatArray, length: Int): String?

    /** Stop following. Returns how long it kept the processor busy, in ms. */
    @JvmStatic
    external fun hush(): Int

    @JvmStatic
    external fun transcribe(samples: FloatArray, length: Int, terms: String): String
}

/**
 * The one thread the engine works on. The model takes about 90 MB, so it is
 * loaded when the keyboard comes up and dropped some time after it is gone.
 */
object EngineThread {
    private const val KEEP_MS = 5 * 60_000L

    private val handler by lazy {
        val thread = HandlerThread("engine", Process.THREAD_PRIORITY_DISPLAY)
        thread.start()
        Handler(thread.looper)
    }
    private var loaded = false
    private val unload = Runnable {
        Engine.unload()
        OtherEngine.unload()
        loaded = false
    }

    fun post(delayMs: Long = 0, work: () -> Unit) {
        handler.postDelayed(work, delayMs)
    }

    /** Have the model ready; safe to call again and again. */
    fun prepare(context: Context) {
        val app = context.applicationContext
        val assets = app.assets
        handler.removeCallbacks(unload)
        handler.post {
            if (loaded) return@post
            val asr = assets.openFd("tr-az.tzf.bin")
            val vad = assets.openFd("silero_vad.onnx.bin")
            Engine.load(
                asr.parcelFileDescriptor.detachFd(), asr.startOffset, asr.length,
                vad.parcelFileDescriptor.detachFd(), vad.startOffset, vad.length,
            )
            loaded = true
            val models = Models(app)
            val model = models.chosen
            if (model.files != null && models.isHere(model)) {
                try {
                    OtherEngine.load(models.folder(model).path)
                } catch (error: IllegalStateException) {
                    // The dictation will try again and say so.
                    Log.e("Fisilti", "model", error)
                }
            }
        }
    }

    fun release() {
        handler.removeCallbacks(unload)
        handler.postDelayed(unload, KEEP_MS)
    }
}
