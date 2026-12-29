package com.umitaltintas.fisilti

import android.annotation.SuppressLint
import android.content.Context
import android.media.AudioAttributes
import android.media.AudioFocusRequest
import android.media.AudioFormat
import android.media.AudioManager
import android.media.AudioRecord
import android.media.MediaRecorder
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.util.Log
import java.io.File
import java.io.IOException
import kotlin.concurrent.thread
import kotlin.math.sqrt

/**
 * One dictation, from pressing the button to the final text: the microphone
 * is read on its own thread, the engine follows on [EngineThread], and the
 * callbacks come on the main thread. Used once.
 */
class Dictation(private val context: Context, private val events: Events) {
    interface Events {
        /** Loudness between 0 and 1, about twenty times a second. */
        fun onLevel(level: Float)

        fun onText(text: String)

        /** The final text; empty when nothing was said. [note]: something the
         * user should know about it. */
        fun onDone(text: String, note: Int?)

        fun onError(message: Int)
    }

    private val main = Handler(Looper.getMainLooper())
    private val terms = Terms(context).joined()
    private val pace = context.getSharedPreferences("pace", Context.MODE_PRIVATE)

    private val lock = Any()
    private var samples = FloatArray(RATE * 10)
    private var length = 0

    @Volatile
    private var stopAt = 0L

    @Volatile
    private var cancelled = false

    /** Samples the live pass has had, or -1 once it stopped. Engine thread. */
    private var followed = -1

    private val audio = context.getSystemService(AudioManager::class.java)
    private val focus = AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN_TRANSIENT_EXCLUSIVE)
        .setAudioAttributes(
            AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_ASSISTANT)
                .setContentType(AudioAttributes.CONTENT_TYPE_SPEECH).build()
        )
        .build()

    /** Needs the microphone permission. */
    fun start() {
        EngineThread.prepare(context)
        thread(name = "microphone") { record() }
        EngineThread.post {
            if (cancelled) return@post
            attempt {
                Engine.listen(terms, pace.getBoolean("slow", false))
                followed = 0
                follow()
            }
        }
    }

    /** End of speech; [Events.onDone] follows. */
    fun stop() {
        if (stopAt == 0L) stopAt = SystemClock.uptimeMillis() + TAIL_MS
    }

    /** Throw it away; no more callbacks. */
    fun cancel() {
        cancelled = true
        stop()
        main.removeCallbacksAndMessages(null)
    }

    @SuppressLint("MissingPermission")
    private fun record() {
        if (BuildConfig.DEBUG && File(context.filesDir, "speech.pcm").exists()) return replay()
        val smallest = AudioRecord.getMinBufferSize(
            RATE, AudioFormat.CHANNEL_IN_MONO, AudioFormat.ENCODING_PCM_16BIT
        )
        val recorder = try {
            AudioRecord(
                MediaRecorder.AudioSource.VOICE_RECOGNITION, RATE,
                AudioFormat.CHANNEL_IN_MONO, AudioFormat.ENCODING_PCM_16BIT,
                maxOf(smallest, RATE),
            )
        } catch (error: IllegalArgumentException) {
            Log.w(TAG, "no recorder", error)
            null
        }
        audio.requestAudioFocus(focus)
        try {
            if (recorder?.state != AudioRecord.STATE_INITIALIZED) {
                return report(R.string.microphone_busy)
            }
            recorder.startRecording()
            if (recorder.recordingState != AudioRecord.RECORDSTATE_RECORDING) {
                return report(R.string.microphone_busy)
            }
            val block = ShortArray(RATE / 20)
            while (!cancelled && (stopAt == 0L || SystemClock.uptimeMillis() < stopAt)) {
                val read = recorder.read(block, 0, block.size)
                if (read < 0) return report(R.string.microphone_busy)
                keep(block, read)
                if (length >= RATE * MAX_SECONDS) stop()
            }
        } finally {
            recorder?.release()
            audio.abandonAudioFocusRequest(focus)
        }
        EngineThread.post { finish() }
    }

    /** Debug builds: a 16 kHz 16-bit recording in place of the microphone, for
     * emulators without one. */
    private fun replay() {
        val speech = File(context.filesDir, "speech.pcm").readBytes()
        val shorts = java.nio.ByteBuffer.wrap(speech).order(java.nio.ByteOrder.LITTLE_ENDIAN).asShortBuffer()
        val block = ShortArray(RATE / 20)
        while (!cancelled && (stopAt == 0L || SystemClock.uptimeMillis() < stopAt)) {
            val read = minOf(block.size, shorts.remaining())
            shorts.get(block, 0, read)
            block.fill(0, read)
            keep(block, block.size)
            Thread.sleep(50)
        }
        EngineThread.post { finish() }
    }

    private fun keep(block: ShortArray, read: Int) {
        var sum = 0f
        synchronized(lock) {
            if (length + read > samples.size) samples = samples.copyOf(samples.size * 2)
            for (i in 0 until read) {
                val x = block[i] / 32768f
                sum += x * x
                samples[length + i] = x
            }
            length += read
        }
        val level = sqrt(sum / maxOf(read, 1))
        main.post { if (!cancelled) events.onLevel(level) }
    }

    /** One step of the live pass, then back to the queue: the end of the
     * dictation must not wait for all of it. */
    private fun follow() {
        if (followed < 0 || cancelled || stopAt != 0L) return
        val step = synchronized(lock) {
            val waiting = length - followed
            when {
                // This phone does not keep up: no more live words.
                waiting > RATE * MAX_LAG_SECONDS -> null
                waiting >= STEP -> samples.copyOfRange(followed, followed + STEP)
                else -> FloatArray(0)
            }
        } ?: return hush()
        if (step.isNotEmpty()) {
            followed += step.size
            Engine.push(step, step.size)?.let { text ->
                val words = text.replace('\n', ' ').trim()
                main.post { if (!cancelled && stopAt == 0L) events.onText(words) }
            }
        }
        EngineThread.post(if (step.isEmpty()) 30 else 0) { attempt(::follow) }
    }

    private fun hush() {
        if (followed < 0) return
        val busy = Engine.hush()
        val heard = followed * 1000L / RATE
        followed = -1
        // Remembered for next time: a phone this busy gets the cheaper pass.
        if (heard > 2000) pace.edit().putBoolean("slow", busy > heard * 0.45).apply()
        Log.i(TAG, "live: $busy ms of work for $heard ms of speech")
    }

    private fun finish() {
        hush()
        if (cancelled) return
        val (all, count) = synchronized(lock) { samples to length }
        val models = Models(context)
        val model = models.chosen.takeIf { models.isHere(it) } ?: SpeechModel.TINYASR
        if (model.cloud != null) {
            thread(name = "cloud") { askCloud(model.cloud, all, count) }
            return
        }
        attempt {
            write(model.id, count) {
                if (model == SpeechModel.TINYASR) {
                    Engine.transcribe(all, count, terms)
                } else {
                    OtherEngine.load(models.folder(model).path)
                    OtherEngine.transcribe(all, count, terms)
                }
            }
        }
    }

    /** Whatever goes wrong on the way there, the phone still writes the text. */
    private fun askCloud(model: String, all: FloatArray, count: Int) {
        val key = CloudKey(context).read()
        val problem = if (key == null) {
            R.string.cloud_needs_key
        } else {
            try {
                return write(model, count) {
                    OtherEngine.correct(Cloud.transcribe(key, model, all, count, terms), terms)
                }
            } catch (error: IOException) {
                Log.w(TAG, "cloud: ${error.javaClass.simpleName} ${error.message?.take(40)}")
                when ((error as? Cloud.Refused)?.code) {
                    401, 403 -> R.string.cloud_bad_key
                    402 -> R.string.cloud_no_credit
                    else -> R.string.cloud_failed
                }
            }
        }
        EngineThread.post {
            attempt { write("fallback", count, problem) { Engine.transcribe(all, count, terms) } }
        }
    }

    private fun write(by: String, count: Int, note: Int? = null, work: () -> String) {
        if (cancelled) return
        val started = SystemClock.uptimeMillis()
        val text = work().trim()
        // Lengths only, never the text.
        Log.i(TAG, "$by: ${SystemClock.uptimeMillis() - started} ms for ${count * 1000L / RATE} ms")
        main.post { if (!cancelled) events.onDone(text, note) }
    }

    private inline fun attempt(work: () -> Unit) {
        try {
            work()
        } catch (error: IllegalStateException) {
            Log.e(TAG, "engine", error)
            report(R.string.failed)
        }
    }

    private fun report(message: Int) {
        main.post { if (!cancelled) events.onError(message) }
    }

    private companion object {
        const val TAG = "Fisilti"
        const val RATE = 16_000
        const val STEP = RATE / 10
        const val MAX_LAG_SECONDS = 4
        const val MAX_SECONDS = 180

        /** The last word is often still on its way when the button is let go. */
        const val TAIL_MS = 150L
    }
}
