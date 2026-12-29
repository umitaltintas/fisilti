package com.umitaltintas.fisilti

import android.Manifest
import android.content.Intent
import android.content.pm.PackageManager
import android.content.res.Configuration
import android.inputmethodservice.InputMethodService
import android.text.InputType
import android.view.KeyEvent
import android.view.View
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import androidx.core.view.WindowCompat

/**
 * The keyboard: letters and voice in one place. The word being typed stays
 * open ("composing") until a space or a mark ends it; then the engine's
 * reading of it is written.
 */
class FisiltiKeyboard : InputMethodService(), KeyboardView.Listener, Dictation.Events {
    private lateinit var settings: Settings
    private var board: KeyboardView? = null

    /** The field takes words that still change, and wants help with them. */
    private var composes = false
    private var suggests = false
    private var learns = false

    /** The word being typed, as the engine reads it. */
    private var word: Typing.Reply? = null

    /** The hits of that word, and of the one before it. */
    private class Hit(val c: Char, val x: Float, val y: Float, val placed: Boolean)
    private var hits = ArrayList<Hit>()
    private var lastHits = ArrayList<Hit>()

    /** A space that may have been a letter: what was written up to it, and
     * where it was hit. */
    private class Guess(val written: String, val x: Float, val y: Float)
    private var guess: Guess? = null

    /** The user took a correction back: leave this word alone. */
    private var asTyped = false

    /** Part of something that is no word, "user_name" or "v2", or in the
     * middle of one. */
    private var bare = false
    private var shown: List<String> = emptyList()

    /** What the last correction replaced: typed, written with what followed. */
    private var corrected: Pair<String, String>? = null

    /** The word before, when the next one may still change it. */
    private var earlier: String? = null

    /** The space after a chosen suggestion; a mark takes its place. */
    private var ownSpace = false
    private var lastSpace = 0L

    override fun onCreate() {
        super.onCreate()
        settings = Settings(this)
    }

    override fun onCreateInputView(): View {
        val board = KeyboardView(this, this)
        this.board = board
        colorGestureBar()
        return board
    }

    /** Dark icons on the light board. */
    private fun colorGestureBar() {
        val window = window?.window ?: return
        val dark = resources.configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK ==
            Configuration.UI_MODE_NIGHT_YES
        WindowCompat.getInsetsController(window, window.decorView).isAppearanceLightNavigationBars = !dark
    }

    override fun onEvaluateFullscreenMode() = false

    override fun onConfigurationChanged(newConfig: Configuration) {
        abandon()
        super.onConfigurationChanged(newConfig)
    }

    override fun onStartInputView(info: EditorInfo, restarting: Boolean) {
        super.onStartInputView(info, restarting)
        // The field may announce itself again while words come in.
        if (restarting && dictation != null) return
        abandon()
        inserted = null
        forgetWord()
        corrected = null

        val kind = info.inputType and InputType.TYPE_MASK_CLASS
        val variation = info.inputType and InputType.TYPE_MASK_VARIATION
        val isText = kind == InputType.TYPE_CLASS_TEXT
        val password = isPassword(info)
        val address = isText && variation in ADDRESSES
        val quiet = info.inputType and InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS != 0
        composes = isText && !password && !address
        suggests = composes && !quiet
        learns = suggests && info.imeOptions and EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING == 0

        val board = board ?: return
        board.canTalk = !password
        board.vibrate = settings.vibrate
        Updates.check(this)
        board.news = Updates.available(this) != null
        val action = info.imeOptions and EditorInfo.IME_MASK_ACTION
        val newLine = info.imeOptions and EditorInfo.IME_FLAG_NO_ENTER_ACTION != 0
        board.show(
            page = if (isText || kind == 0) Page.LETTERS else Page.SYMBOLS,
            turkishKeys = settings.turkishKeys,
            field = when {
                isText && variation == InputType.TYPE_TEXT_VARIATION_URI -> Field.URL
                address -> Field.EMAIL
                else -> Field.TEXT
            },
            enterAction = if (newLine) EditorInfo.IME_ACTION_NONE else action,
        )
        board.suggest(emptyList())
        updateShift()
        Typing.prepare(this) {
            board.reportKeys()
            if (word == null) offerNext()
        }
        if (!password) EngineThread.prepare(this)
    }

    override fun onFinishInputView(finishingInput: Boolean) {
        abandon()
        forgetWord()
        EngineThread.release()
        Typing.store(this)
        super.onFinishInputView(finishingInput)
    }

    override fun onDestroy() {
        abandon()
        super.onDestroy()
    }

    private fun isPassword(info: EditorInfo): Boolean {
        val variation = info.inputType and InputType.TYPE_MASK_VARIATION
        return when (info.inputType and InputType.TYPE_MASK_CLASS) {
            InputType.TYPE_CLASS_TEXT -> variation in PASSWORDS
            InputType.TYPE_CLASS_NUMBER -> variation == InputType.TYPE_NUMBER_VARIATION_PASSWORD
            else -> false
        }
    }

    // ------------------------------------------------------------ typing

    override fun onCharacter(c: Char, x: Float, y: Float, placed: Boolean) {
        val field = currentInputConnection ?: return
        inserted = null
        val inWord = c.isLetter() || c == '\'' && word != null
        if (!inWord || !composes) {
            if (inWord) field.commitText(c.toString(), 1) else mark(c)
            updateShift()
            return
        }
        corrected = null
        guess = null
        ownSpace = false
        if (word == null) begin(field.getTextBeforeCursor(CONTEXT, 0)?.toString() ?: "")
        val reply = Typing.hit(c, x, y, placed)
        if (reply == null) {
            // Still loading: letters go in as they are.
            field.commitText(c.toString(), 1)
            forgetWord()
            return
        }
        hits += Hit(c, x, y, placed)
        show(reply)
    }

    /** A new word, or more of the one the cursor stands behind. */
    private fun begin(before: String) {
        val open = before.takeLastWhile { it.isLetter() || it == '\'' }.trimStart('\'')
        val rest = before.dropLast(open.length)
        val inside = currentInputConnection?.getTextAfterCursor(1, 0)?.firstOrNull()?.isLetter() == true
        bare = inside || rest.isNotEmpty() && (rest.last().isDigit() || rest.last() in JOINS)
        Typing.setContext(rest)
        asTyped = false
        if (open.isEmpty() || open.length > 30) return
        val end = cursor
        if (end < open.length || currentInputConnection?.setComposingRegion(end - open.length, end) != true) return
        for (letter in open) {
            word = Typing.hit(letter, 0f, 0f, false)
            hits += Hit(letter, 0f, 0f, false)
        }
        // It was written this way on purpose.
        asTyped = true
    }

    private fun show(reply: Typing.Reply) {
        word = reply
        currentInputConnection?.setComposingText(reply.typed, 1)
        offer(reply)
    }

    private fun correction(reply: Typing.Reply) =
        reply.correction?.takeIf { suggests && settings.correct && !asTyped && !bare }

    private fun offer(reply: Typing.Reply) {
        if (!suggests) return
        val correction = correction(reply)
        val others = reply.others.filter { it != correction }
        shown = if (correction != null) {
            listOfNotNull(reply.typed, correction, others.getOrNull(0))
        } else {
            listOfNotNull(others.getOrNull(0), reply.typed, others.getOrNull(1))
        }
        board?.suggest(shown, if (correction != null) 1 else -1)
    }

    private fun offerNext() {
        if (!suggests) return
        Typing.setContext(currentInputConnection?.getTextBeforeCursor(CONTEXT, 0)?.toString() ?: "")
        shown = Typing.nextWords().map { if (board?.shift == KeyboardView.Shift.OFF) it else capital(it) }
        board?.suggest(shown)
    }

    private fun capital(word: String) =
        (if (word[0] == 'i') "İ" else word[0].uppercase()) + word.drop(1)

    /** Writes the open word, corrected, with what ends it. */
    private fun finish(after: String) {
        val field = currentInputConnection ?: return
        val reply = word
        if (reply == null) {
            if (after.isNotEmpty()) field.commitText(after, 1)
            return
        }
        val correction = correction(reply)
        val text = correction ?: reply.typed
        val before = earlier
        val better = before?.let { betterBefore(field, it, reply.typed, text) }
        if (better != null) {
            field.beginBatchEdit()
            field.commitText("", 1)
            field.deleteSurroundingText(before.length + 1, 0)
            field.commitText("$better $text$after", 1)
            field.endBatchEdit()
        } else {
            field.commitText(text + after, 1)
        }
        val open = after == " " && suggests && settings.correct && !asTyped && !bare
        Typing.finish(if (open) text else "")
        earlier = text.takeIf { open }
        if (learns && !bare) Typing.learn(text, asTyped)
        corrected = when {
            better != null -> "$before ${reply.typed}" to "$better $text$after"
            correction != null -> reply.typed to correction + after
            else -> null
        }
        forgetWord()
    }

    /** What the word before should have been, if this one says so and it still
     * stands there. */
    private fun betterBefore(field: InputConnection, before: String, typed: String, text: String): String? {
        if (asTyped || bare || !suggests || !settings.correct) return null
        val stands = "$before $typed"
        val there = field.getTextBeforeCursor(stands.length + 1, 0)?.toString() ?: return null
        // The whole word, not the end of a longer one.
        val whole = there.length == stands.length || !there[0].isLetterOrDigit() && there[0] !in JOINS && there[0] != '\''
        return if (there.endsWith(stands) && whole) Typing.secondThought(text) else null
    }

    private fun forgetWord() {
        if (word != null) {
            lastHits = hits
            hits = ArrayList()
        }
        word = null
        asTyped = false
    }

    private fun mark(c: Char) {
        val field = currentInputConnection ?: return
        // "word ." closes up.
        if (ownSpace && c in CLOSING) {
            field.deleteSurroundingText(1, 0)
            field.commitText(c.toString(), 1)
            corrected = null
        } else if (c.isDigit() || c in JOINS) {
            asTyped = true
            finish(c.toString())
        } else {
            finish(c.toString())
        }
        ownSpace = false
        shown = emptyList()
        board?.suggest(shown)
    }

    override fun isInWord() = word != null && suggests && settings.correct

    override fun isAfterSpace() = suggests && settings.correct && word == null &&
        currentInputConnection?.getTextBeforeCursor(1, 0)?.lastOrNull() == ' '

    /** A second space right after a guessed one: the first was a letter. */
    private fun undoGuess(field: InputConnection): Boolean {
        val guess = guess ?: return false
        this.guess = null
        val taps = lastHits
        if (word != null || field.getTextBeforeCursor(guess.written.length, 0)?.toString() != guess.written) return false
        val letter = "cvbnm".minBy { kotlin.math.abs(board?.columnOfLetter(it)?.minus(guess.x) ?: 9f) }
        field.beginBatchEdit()
        field.deleteSurroundingText(guess.written.length, 0)
        begin(field.getTextBeforeCursor(CONTEXT, 0)?.toString() ?: "")
        for (hit in taps + Hit(letter, guess.x, guess.y, true)) {
            word = Typing.hit(hit.c, hit.x, hit.y, hit.placed)
            hits += hit
        }
        finish(" ")
        field.endBatchEdit()
        return true
    }

    override fun onSpace(x: Float, y: Float) {
        val field = currentInputConnection ?: return
        inserted = null
        if (undoGuess(field)) {
            lastSpace = 0
            offerNext()
            return
        }
        val now = android.os.SystemClock.uptimeMillis()
        val before = field.getTextBeforeCursor(2, 0) ?: ""
        val twice = word == null && composes && now - lastSpace < 700 &&
            before.length == 2 && before[1] == ' ' && (before[0].isLetterOrDigit() || before[0] in ")\"'")
        if (twice) {
            field.deleteSurroundingText(1, 0)
            field.commitText(". ", 1)
            corrected = null
            lastSpace = 0
        } else {
            val open = word
            val written = open?.let { (correction(it) ?: it.typed) + " " }
            finish(" ")
            guess = if (written != null && board?.spaceGuessed == true) Guess(written, x, y) else null
            lastSpace = now
        }
        ownSpace = false
        updateShift()
        offerNext()
    }

    override fun onBackspace(repeated: Int) {
        val field = currentInputConnection ?: return
        inserted = null
        ownSpace = false
        val undo = corrected
        corrected = null
        if (word == null) earlier = null
        guess = null
        val open = word
        if (open != null) {
            val rest = if (repeated > 20) null else Typing.takeBack()
            if (rest == null || rest.typed.isEmpty()) {
                field.commitText("", 1)
                forgetWord()
                updateShift()
                offerNext()
            } else {
                hits.removeLastOrNull()
                show(rest)
            }
            return
        }
        if (undo != null && repeated == 0) {
            val (typed, written) = undo
            if (field.getTextBeforeCursor(written.length, 0)?.toString() == written) {
                // The user meant what they typed.
                field.beginBatchEdit()
                field.deleteSurroundingText(written.length, 0)
                field.commitText(typed, 1)
                field.endBatchEdit()
                if (learns) Typing.learn(typed, true)
                board?.suggest(emptyList())
                return
            }
        }
        if (repeated > 20) {
            // Held for long: whole words.
            val before = field.getTextBeforeCursor(CONTEXT, 0)?.toString() ?: ""
            val word = before.trimEnd().takeLastWhile { !it.isWhitespace() }.length
            val spaces = before.length - before.trimEnd().length
            if (field.getSelectedText(0).isNullOrEmpty() && word + spaces > 0) {
                field.deleteSurroundingText(word + spaces, 0)
                return
            }
        }
        // The app knows best how much one step is: a selection, an emoji.
        sendDownUpKeyEvents(KeyEvent.KEYCODE_DEL)
        if (repeated == 0) {
            shown = emptyList()
            board?.suggest(shown)
        }
        updateShift()
    }

    override fun onEnter() {
        inserted = null
        finish("")
        corrected = null
        // The field's own action (send, search) or a new line.
        sendKeyChar('\n')
        updateShift()
    }

    override fun onSuggestion(index: Int) {
        val text = shown.getOrNull(index) ?: return
        val field = currentInputConnection ?: return
        val typed = word?.typed
        field.commitText("$text ", 1)
        earlier = null
        // Chosen against a correction, it is a word from now on.
        if (learns) Typing.learn(text, text == typed)
        forgetWord()
        corrected = null
        ownSpace = true
        updateShift()
        offerNext()
    }

    override fun onSettings() {
        finish("")
        startActivity(
            Intent(this, MainActivity::class.java)
                .putExtra(MainActivity.SHOW_SETTINGS, true)
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        )
        requestHideSelf(0)
    }

    override fun onMoveCursor(steps: Int) {
        val field = currentInputConnection ?: return
        if (word != null) {
            field.finishComposingText()
            forgetWord()
            board?.suggest(emptyList())
        }
        corrected = null
        val key = if (steps > 0) KeyEvent.KEYCODE_DPAD_RIGHT else KeyEvent.KEYCODE_DPAD_LEFT
        val before = field.getTextBeforeCursor(1, 0)
        val after = field.getTextAfterCursor(1, 0)
        // At the end of the text an arrow would leave the field.
        if (if (steps > 0) after.isNullOrEmpty() else before.isNullOrEmpty()) return
        repeat(kotlin.math.abs(steps)) { sendDownUpKeyEvents(key) }
    }

    private var cursor = 0

    override fun onUpdateSelection(
        oldStart: Int, oldEnd: Int, newStart: Int, newEnd: Int, composingStart: Int, composingEnd: Int,
    ) {
        super.onUpdateSelection(oldStart, oldEnd, newStart, newEnd, composingStart, composingEnd)
        cursor = newEnd
        // The cursor was moved out of the word being typed.
        if (word != null && dictation == null && (newStart != newEnd || newEnd != composingEnd)) {
            currentInputConnection?.finishComposingText()
            forgetWord()
            board?.suggest(emptyList())
            updateShift()
        }
    }

    private fun updateShift() {
        val board = board ?: return
        if (board.shift == KeyboardView.Shift.LOCKED) return
        val type = currentInputEditorInfo?.inputType ?: 0
        val caps = if (composes) currentInputConnection?.getCursorCapsMode(type) ?: 0 else 0
        board.shift = if (caps != 0) KeyboardView.Shift.ONCE else KeyboardView.Shift.OFF
    }

    // --------------------------------------------------------- dictation

    private var dictation: Dictation? = null

    /** A space, when the dictation follows a word, and when one follows it. */
    private var lead = ""
    private var trail = ""

    /** What the last dictation wrote, while it can still be taken back. */
    private var inserted: String? = null

    override fun onTalkStart(): Boolean {
        if (dictation != null) return false
        if (checkSelfPermission(Manifest.permission.RECORD_AUDIO) != PackageManager.PERMISSION_GRANTED) {
            // Only an activity may ask.
            startActivity(
                Intent(this, MainActivity::class.java)
                    .putExtra(MainActivity.ASK_MICROPHONE, true)
                    .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            )
            return false
        }
        finish("")
        corrected = null
        val before = currentInputConnection?.getTextBeforeCursor(1, 0)?.lastOrNull()
        lead = if (before == null || before.isWhitespace() || before in NO_SPACE_AFTER) "" else " "
        val after = currentInputConnection?.getTextAfterCursor(1, 0)?.firstOrNull()
        trail = if (after?.isLetterOrDigit() == true) " " else ""
        inserted = null
        dictation = Dictation(this, this).also { it.start() }
        return true
    }

    override fun onTalkEnd() {
        dictation?.stop()
    }

    override fun onTalkCancel() = abandon()

    override fun onLevel(level: Float) {
        board?.hear(level)
    }

    override fun onText(text: String) {
        if (composes && text.isNotEmpty()) currentInputConnection?.setComposingText(lead + text, 1)
    }

    override fun onDone(text: String, note: Int?) {
        dictation = null
        // Takes the place of the words shown so far.
        inserted = (lead + text + trail).takeIf { text.isNotEmpty() }
        currentInputConnection?.commitText(inserted ?: "", 1)
        board?.rest()
        val message = if (text.isEmpty()) R.string.nothing_heard else note ?: R.string.key_undo
        board?.say(getString(message), undo = message == R.string.key_undo)
        updateShift()
    }

    override fun onError(message: Int) {
        abandon()
        board?.rest()
        board?.say(getString(message))
    }

    override fun onUndo() {
        val text = inserted ?: return
        inserted = null
        val field = currentInputConnection ?: return
        // Only while it is still what stands before the cursor.
        if (field.getTextBeforeCursor(text.length, 0)?.toString() == text) {
            field.deleteSurroundingText(text.length, 0)
        }
        board?.say(null)
        updateShift()
    }

    private fun abandon() {
        dictation?.let {
            it.cancel()
            currentInputConnection?.commitText("", 1)
        }
        dictation = null
    }

    private companion object {
        const val CONTEXT = 100
        const val NO_SPACE_AFTER = "([{\"“‘'/@#"

        /** Marks that close up to the word before them. */
        const val CLOSING = ".,!?:;)…"

        /** Marks inside names and addresses, where words are not words. */
        const val JOINS = "@#_/\\&=+*~`|<>\$"
        val PASSWORDS = setOf(
            InputType.TYPE_TEXT_VARIATION_PASSWORD,
            InputType.TYPE_TEXT_VARIATION_WEB_PASSWORD,
            InputType.TYPE_TEXT_VARIATION_VISIBLE_PASSWORD,
        )
        val ADDRESSES = setOf(
            InputType.TYPE_TEXT_VARIATION_URI,
            InputType.TYPE_TEXT_VARIATION_EMAIL_ADDRESS,
            InputType.TYPE_TEXT_VARIATION_WEB_EMAIL_ADDRESS,
        )
    }
}
