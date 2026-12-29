package com.umitaltintas.fisilti

import android.content.Context
import java.io.File
import java.util.concurrent.Executors

/** What the typed letters mean: Turkish and English at once (engine/typing). */
object Typing {
    init {
        System.loadLibrary("fisilti")
    }

    /** What was typed, and what it was probably meant to be. */
    class Reply(val typed: String, val correction: String?, val others: List<String>)

    private val worker = Executors.newSingleThreadExecutor()

    @Volatile
    private var ready = false

    fun prepare(context: Context, then: () -> Unit) {
        val app = context.applicationContext
        val terms = Terms(app).joined()
        worker.execute {
            if (!ready) {
                val learned = file(app).takeIf { it.exists() }?.readText() ?: ""
                load(app.assets.open("typing.bin").use { it.readBytes() }, learned)
                ready = true
            }
            setTerms(terms)
            app.mainExecutor.execute(then)
        }
    }

    /** Keep what was learned. */
    fun store(context: Context) {
        val app = context.applicationContext
        worker.execute {
            val learned = save() ?: return@execute
            val new = File(app.noBackupFilesDir, "learned.new")
            new.writeText(learned)
            new.renameTo(file(app))
        }
    }

    fun forgetAll(context: Context) {
        val app = context.applicationContext
        worker.execute {
            file(app).delete()
            ready = false
        }
    }

    private fun file(context: Context) = File(context.noBackupFilesDir, "learned.txt")

    fun hit(letter: Char, x: Float, y: Float, placed: Boolean) =
        parse(tap(letter.code, x, y, placed))

    fun takeBack() = parse(untap())

    fun nextWords(): List<String> = next().lines().filter { it.isNotEmpty() }

    private fun parse(lines: String?): Reply? {
        val parts = lines?.split('\n') ?: return null
        return Reply(parts[0], parts[1].ifEmpty { null }, parts.drop(2))
    }

    @JvmStatic
    private external fun load(data: ByteArray, learned: String)

    @JvmStatic
    private external fun setTerms(terms: String)

    /** Letters with x, y of each key's middle in key widths and row heights. */
    @JvmStatic
    external fun setKeys(letters: String, places: FloatArray)

    /** Begin a word after this text. */
    @JvmStatic
    external fun setContext(before: String)

    @JvmStatic
    private external fun tap(letter: Int, x: Float, y: Float, placed: Boolean): String?

    /** A hit between the last row of letters (2) and the space bar (3): does the
     * word sooner end here or go on? */
    @JvmStatic
    external fun meansSpace(x: Float, y: Float): Boolean

    /** A hit at the edge of shift or backspace: does the word go on with a
     * letter there? */
    @JvmStatic
    external fun meansLetter(x: Float, y: Float): Boolean

    @JvmStatic
    private external fun untap(): String?

    @JvmStatic
    private external fun next(): String

    /** What the word before was after all, now that this one follows it. */
    @JvmStatic
    external fun secondThought(next: String): String?

    /** The open word ends like this; empty when the user chose it. */
    @JvmStatic
    external fun finish(written: String)

    @JvmStatic
    external fun learn(word: String, chosen: Boolean)

    @JvmStatic
    private external fun save(): String?
}
