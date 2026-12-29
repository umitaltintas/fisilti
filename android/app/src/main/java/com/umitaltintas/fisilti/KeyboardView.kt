package com.umitaltintas.fisilti

import android.annotation.SuppressLint
import android.content.Context
import android.content.res.Configuration
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Rect
import android.graphics.RectF
import android.graphics.Typeface
import android.graphics.drawable.Drawable
import android.os.Build
import android.os.Bundle
import android.os.SystemClock
import android.view.HapticFeedbackConstants
import android.view.MotionEvent
import android.view.View
import android.view.WindowInsets
import android.view.accessibility.AccessibilityEvent
import android.view.inputmethod.EditorInfo
import androidx.core.view.ViewCompat
import androidx.core.view.accessibility.AccessibilityNodeInfoCompat
import androidx.customview.widget.ExploreByTouchHelper
import java.util.Locale
import kotlin.math.abs
import kotlin.math.max
import kotlin.math.pow
import kotlin.math.sin

/**
 * The whole keyboard is one view: a strip with suggestions over the rows of
 * keys. It only draws and follows fingers; [Listener] decides what a key does.
 */
@SuppressLint("ViewConstructor")
class KeyboardView(context: Context, private val listener: Listener) : View(context) {
    interface Listener {
        /** A character; ([x], [y]) in key widths and rows when a letter was
         * aimed at, not picked from a long press. */
        fun onCharacter(c: Char, x: Float, y: Float, placed: Boolean)
        /** ([x], [y]) as for a letter: it may turn out to have been one. */
        fun onSpace(x: Float, y: Float)

        /** A word is being typed and may be corrected. */
        fun isInWord(): Boolean
        fun isAfterSpace(): Boolean
        fun onBackspace(repeated: Int)
        fun onEnter()
        fun onSuggestion(index: Int)
        fun onSettings()

        /** Whether a dictation really started. */
        fun onTalkStart(): Boolean
        fun onTalkEnd()
        fun onTalkCancel()
        fun onMoveCursor(steps: Int)
        fun onUndo()
    }

    enum class Shift { OFF, ONCE, LOCKED }
    enum class Voice { OFF, HELD, LATCHED, WRITING }

    // ------------------------------------------------------------- state

    var shift = Shift.OFF
        set(value) {
            if (field != value) {
                field = value
                invalidate()
            }
        }

    var page = Page.LETTERS
        private set
    private var turkishKeys = false
    private var field = Field.TEXT
    private var enterAction = EditorInfo.IME_ACTION_NONE
    private var rows = rows(page, turkishKeys, field)

    /** The words on the strip and which of them the space bar will write. */
    private var words: List<String> = emptyList()
    private var bold = -1
    private var note: String? = null
    private var canUndo = false

    var canTalk = true
        set(value) {
            field = value
            invalidate()
        }
    var vibrate = true

    /** A dot on the settings button: there is a newer version. */
    var news = false
        set(value) {
            field = value
            invalidate()
        }

    var voice = Voice.OFF
        private set
    private val levels = FloatArray(48)
    private var loudest = 0.01f

    fun show(page: Page, turkishKeys: Boolean, field: Field, enterAction: Int) {
        this.turkishKeys = turkishKeys
        this.field = field
        this.enterAction = enterAction
        voice = Voice.OFF
        open(page)
    }

    private fun open(page: Page) {
        this.page = page
        rows = rows(page, turkishKeys, field)
        place()
        touch.invalidateRoot()
        invalidate()
    }

    fun suggest(words: List<String>, bold: Int = -1) {
        this.words = words
        this.bold = bold
        note = null
        canUndo = false
        invalidate()
    }

    /** A message in place of the suggestions. */
    fun say(text: String?, undo: Boolean = false) {
        words = emptyList()
        note = text
        canUndo = undo
        invalidate()
        if (text != null) announceForAccessibility(text)
    }

    fun rest() {
        voice = Voice.OFF
        invalidate()
    }

    fun hear(level: Float) {
        loudest = max(max(loudest * 0.99f, level), 0.01f)
        levels.copyInto(levels, 1, 0, levels.size - 1)
        levels[0] = (level / loudest).pow(0.7f)
        invalidate()
    }

    // ------------------------------------------------------------ layout

    private val density = resources.displayMetrics.density
    private fun dp(value: Float) = value * density

    private val landscape = resources.configuration.orientation == Configuration.ORIENTATION_LANDSCAPE
    private val stripHeight = dp(if (landscape) 38f else 46f)
    private val rowHeight = dp(if (landscape) 42f else 54f)
    private val side = dp(3f)
    private val iconWidth = dp(48f)
    var bottomInset = 0
        private set
    private var unit = 1f

    override fun onMeasure(widthSpec: Int, heightSpec: Int) {
        val height = stripHeight + rowHeight * 4 + dp(6f) + bottomInset
        setMeasuredDimension(MeasureSpec.getSize(widthSpec), height.toInt())
    }

    override fun onSizeChanged(w: Int, h: Int, oldW: Int, oldH: Int) = place()

    // The gesture bar lies over the keyboard's window.
    override fun onApplyWindowInsets(insets: WindowInsets): WindowInsets {
        @Suppress("DEPRECATION")
        val bottom = if (Build.VERSION.SDK_INT >= 30) {
            insets.getInsets(WindowInsets.Type.systemBars()).bottom
        } else {
            insets.systemWindowInsetBottom
        }
        if (bottom != bottomInset) {
            bottomInset = bottom
            requestLayout()
        }
        return insets
    }

    private fun place() {
        if (width == 0) return
        val space = width - 2 * side
        val widest = rows.maxOf { row -> row.sumOf { it.width.toDouble() } }.toFloat()
        unit = space / widest
        rows.forEachIndexed { y, row ->
            // Rows of letters are centred; the last one fills the width.
            val total = row.sumOf { it.width.toDouble() }.toFloat()
            val stretch = y >= 2
            val scale = if (stretch) space / total else unit
            var x = side + if (stretch) 0f else (space - total * unit) / 2
            for (key in row) {
                key.left = x
                key.right = x + key.width * scale
                key.top = stripHeight + y * rowHeight
                key.bottom = key.top + rowHeight
                x = key.right
            }
        }
        if (page == Page.LETTERS) reportKeys()
    }

    /** Tell the engine where the letters are. */
    fun reportKeys() {
        if (width == 0 || page != Page.LETTERS) return
        val letters = rows.flatten().filter { it.isLetter }
        val places = letters.flatMap { listOf(columnOf((it.left + it.right) / 2), rowOf((it.top + it.bottom) / 2)) }
        Typing.setKeys(letters.joinToString("") { it.text }, places.toFloatArray())
    }

    private fun columnOf(x: Float) = (x - side) / unit
    /** 0 in the middle of the first row. */
    private fun rowOf(y: Float) = (y - stripHeight) / rowHeight - 0.5f

    /** The key nearest to a point under the strip. */
    private fun keyAt(x: Float, y: Float): Key {
        val row = rows[((y - stripHeight) / rowHeight).toInt().coerceIn(0, rows.lastIndex)]
        return row.nearest(x)
    }

    private fun List<Key>.nearest(x: Float) = minBy { max(max(it.left - x, x - it.right), 0f) }

    /** Where letters meet the keys around them, the word decides which it was. */
    private fun keyMeant(x: Float, y: Float): Key {
        val key = keyAt(x, y)
        spaceGuessed = false
        if (page != Page.LETTERS) return key
        val row = rowOf(y)
        val space = rows.last().first { it.kind == Kind.SPACE }
        if (!listener.isInWord()) {
            // After a space comes a word, not another space.
            val high = key.kind == Kind.SPACE && row < 2.8f && listener.isAfterSpace()
            return if (high) rows[2].filter { it.isLetter }.nearest(x) else key
        }
        if (row in 2.05f..3f && x in space.left..space.right) {
            val isSpace = Typing.meansSpace(columnOf(x), row)
            spaceGuessed = isSpace
            return if (isSpace) space else rows[2].filter { it.isLetter }.nearest(x)
        }
        if (key.kind != Kind.SHIFT && key.kind != Kind.BACKSPACE) return key
        val letters = rows.take(3).flatten().filter { it.isLetter }
        val letter = letters.minBy { gap(it, x, y) }
        val gap = gap(letter, x, y)
        // Nobody wants capitals in the middle of a word, but backspace often.
        val isLetter = if (key.kind == Kind.SHIFT) {
            shift == Shift.OFF && gap < 0.6f
        } else {
            gap < 0.25f && Typing.meansLetter(columnOf(x), row)
        }
        return if (isLetter) letter else key
    }

    /** How far a point is from a key, in key widths and rows. */
    private fun gap(key: Key, x: Float, y: Float): Float {
        val across = max(max(key.left - x, x - key.right), 0f) / unit
        val down = max(max(key.top - y, y - key.bottom), 0f) / rowHeight
        return max(across, down)
    }

    fun columnOfLetter(letter: Char): Float? =
        rows.flatten().find { it.text == letter.toString() }?.let { columnOf((it.left + it.right) / 2) }

    /** The last space was a hit that could have been a letter. */
    var spaceGuessed = false
        private set

    // ----------------------------------------------------------- fingers

    private inner class Finger(val id: Int, val key: Key, val x: Float, val y: Float) {
        /** The characters of a long press, once open, and the chosen one. */
        var choices: String? = null
        var choice = 0
        var choicesLeft = 0f
        var repeated = 0
        var cursorAt = x
        var movesCursor = false
        var talks = false

        val hold = Runnable { held(this) }
    }

    private val fingers = ArrayList<Finger>(4)
    private var stripDown = -1
    private var lastShift = 0L

    @SuppressLint("ClickableViewAccessibility")
    override fun onTouchEvent(event: MotionEvent): Boolean {
        val i = event.actionIndex
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN, MotionEvent.ACTION_POINTER_DOWN ->
                down(event.getPointerId(i), event.getX(i), event.getY(i))

            MotionEvent.ACTION_MOVE -> for (finger in fingers.toList()) {
                val at = event.findPointerIndex(finger.id)
                if (at >= 0) moved(finger, event.getX(at))
            }

            MotionEvent.ACTION_UP, MotionEvent.ACTION_POINTER_UP -> {
                val id = event.getPointerId(i)
                if (stripDown == id) {
                    stripDown = -1
                    if (event.getY(i) < stripHeight * 1.4f) stripTap(event.getX(i))
                }
                fingers.find { it.id == id }?.let(::up)
            }

            MotionEvent.ACTION_CANCEL -> {
                for (finger in fingers) {
                    removeCallbacks(finger.hold)
                    if (finger.talks) endTalk()
                }
                fingers.clear()
                stripDown = -1
            }
        }
        invalidate()
        return true
    }

    private fun down(id: Int, x: Float, y: Float) {
        if (voice == Voice.LATCHED) {
            // Anywhere but the cross ends it.
            if (y < stripHeight && x < iconWidth) cancelTalk() else endTalk()
            return
        }
        if (voice != Voice.OFF) return
        if (y < stripHeight) {
            stripDown = id
            return
        }
        // Typing fast, the next key goes down before the last one is up.
        fingers.toList().forEach { if (it.key.kind == Kind.TEXT && it.choices == null) up(it) }
        val key = keyMeant(x, y)
        val finger = Finger(id, key, x, y)
        fingers += finger
        feel(HapticFeedbackConstants.KEYBOARD_TAP)
        when (key.kind) {
            Kind.BACKSPACE -> {
                listener.onBackspace(0)
                postDelayed(finger.hold, 380)
            }

            Kind.SPACE -> postDelayed(finger.hold, 260)
            Kind.TEXT -> if (key.more.isNotEmpty()) postDelayed(finger.hold, 320)
            Kind.SHIFT -> {
                val now = SystemClock.uptimeMillis()
                shift = when {
                    now - lastShift < 320 -> Shift.LOCKED
                    shift == Shift.OFF -> Shift.ONCE
                    else -> Shift.OFF
                }
                lastShift = now
            }

            else -> {}
        }
    }

    private fun held(finger: Finger) {
        when (finger.key.kind) {
            Kind.BACKSPACE -> {
                finger.repeated++
                listener.onBackspace(finger.repeated)
                postDelayed(finger.hold, if (finger.repeated > 20) 130 else 55)
            }

            Kind.SPACE -> if (!finger.movesCursor && startTalk(Voice.HELD)) finger.talks = true

            Kind.TEXT -> {
                feel(HapticFeedbackConstants.LONG_PRESS)
                val choices = finger.key.more
                finger.choices = choices
                val cell = choiceWidth()
                val middle = (finger.key.left + finger.key.right) / 2
                finger.choicesLeft = (middle - cell / 2)
                    .coerceIn(side, max(side, width - side - cell * choices.length))
                choose(finger, middle)
            }

            else -> {}
        }
        invalidate()
    }

    private fun choose(finger: Finger, x: Float) {
        val choices = finger.choices ?: return
        finger.choice = ((x - finger.choicesLeft) / choiceWidth()).toInt().coerceIn(0, choices.length - 1)
    }

    private fun moved(finger: Finger, x: Float) {
        if (finger.choices != null) {
            choose(finger, x)
        } else if (finger.key.kind == Kind.SPACE && !finger.talks) {
            val step = dp(9f)
            if (!finger.movesCursor && abs(x - finger.x) > dp(14f)) {
                finger.movesCursor = true
                finger.cursorAt = x
                removeCallbacks(finger.hold)
            }
            if (finger.movesCursor) {
                val steps = ((x - finger.cursorAt) / step).toInt()
                if (steps != 0) {
                    finger.cursorAt += steps * step
                    feel(HapticFeedbackConstants.CLOCK_TICK)
                    listener.onMoveCursor(steps)
                }
            }
        }
    }

    private fun up(finger: Finger) {
        fingers -= finger
        removeCallbacks(finger.hold)
        val key = finger.key
        when (key.kind) {
            Kind.TEXT -> {
                val choices = finger.choices
                val upper = shift != Shift.OFF
                val c = if (choices != null) choices[finger.choice] else key.text[0]
                if (shift == Shift.ONCE && c.isLetter()) shift = Shift.OFF
                listener.onCharacter(
                    if (upper) upperCase(c) else c,
                    columnOf(finger.x), rowOf(finger.y),
                    placed = choices == null,
                )
                if (page != Page.LETTERS && c == '\'') open(Page.LETTERS)
            }

            Kind.SPACE -> when {
                finger.talks -> endTalk()
                !finger.movesCursor -> {
                    listener.onSpace(columnOf(finger.x), rowOf(finger.y))
                    if (page != Page.LETTERS) open(Page.LETTERS)
                }
            }

            Kind.ENTER -> listener.onEnter()
            Kind.SYMBOLS -> open(Page.SYMBOLS)
            Kind.MORE_SYMBOLS -> open(Page.MORE_SYMBOLS)
            Kind.LETTERS -> open(Page.LETTERS)
            Kind.SHIFT, Kind.BACKSPACE -> {}
        }
    }

    private fun upperCase(c: Char) = when (c) {
        // On the small keyboard "i" is also "ı"; the engine picks the capital.
        'i' -> if (turkishKeys) 'İ' else 'I'
        'ı' -> 'I'
        else -> c.uppercaseChar()
    }

    /** The suggestions share the strip between the two buttons. */
    private fun wordWidth() = (width - 2 * iconWidth) / max(words.size, 1)

    private fun stripTap(x: Float) {
        when {
            x < iconWidth -> listener.onSettings()
            x > width - iconWidth -> if (canTalk) startTalk(Voice.LATCHED)
            canUndo -> listener.onUndo()
            words.isNotEmpty() -> {
                val cell = wordWidth()
                val i = ((x - iconWidth) / cell).toInt().coerceIn(0, words.lastIndex)
                feel(HapticFeedbackConstants.KEYBOARD_TAP)
                listener.onSuggestion(i)
            }
        }
    }

    private fun feel(kind: Int) {
        if (vibrate) performHapticFeedback(kind)
    }

    // ------------------------------------------------------------- voice

    private fun startTalk(voice: Voice): Boolean {
        if (!canTalk || !listener.onTalkStart()) return false
        levels.fill(0f)
        loudest = 0.01f
        this.voice = voice
        say(context.getString(if (voice == Voice.HELD) R.string.talking else R.string.talking_tapped))
        feel(HapticFeedbackConstants.LONG_PRESS)
        return true
    }

    private fun endTalk() {
        if (voice != Voice.HELD && voice != Voice.LATCHED) return
        voice = Voice.WRITING
        say(context.getString(R.string.writing))
        feel(HapticFeedbackConstants.KEYBOARD_TAP)
        listener.onTalkEnd()
    }

    private fun cancelTalk() {
        voice = Voice.OFF
        say(null)
        listener.onTalkCancel()
    }

    // ----------------------------------------------------------- drawing

    private fun color(id: Int) = context.getColor(id)
    private val ink = color(R.color.ink)
    private val sub = color(R.color.sub)
    private val accent = color(R.color.accent)
    private val board = color(R.color.board)
    private val keyColor = color(R.color.key)
    private val quietKey = color(R.color.key_quiet)
    private val pressed = color(R.color.key_pressed)
    private val violet = color(R.color.voice)
    private val onViolet = color(R.color.voice_on)

    private val fill = Paint(Paint.ANTI_ALIAS_FLAG)
    private val text = Paint(Paint.ANTI_ALIAS_FLAG).apply { textAlign = Paint.Align.CENTER }
    private val regular = Typeface.create("sans-serif", Typeface.NORMAL)
    private val medium = Typeface.create("sans-serif-medium", Typeface.NORMAL)
    private val box = RectF()

    private fun icon(id: Int) = context.getDrawable(id)!!.mutate()
    private val icons = mapOf(
        Kind.BACKSPACE to icon(R.drawable.ic_backspace),
        Kind.SHIFT to icon(R.drawable.ic_shift),
    )
    private val lock = icon(R.drawable.ic_shift_lock)
    private val mic = icon(R.drawable.ic_mic)
    private val gear = icon(R.drawable.ic_settings)
    private val cross = icon(R.drawable.ic_close)
    private val enter = icon(R.drawable.ic_enter)
    private val send = icon(R.drawable.ic_send)
    private val search = icon(R.drawable.ic_search)
    private val check = icon(R.drawable.ic_check)
    private val forward = icon(R.drawable.ic_next)

    private fun draw(canvas: Canvas, icon: Drawable, x: Float, y: Float, size: Float, color: Int) {
        val half = (dp(size) / 2).toInt()
        icon.setTint(color)
        icon.setBounds(x.toInt() - half, y.toInt() - half, x.toInt() + half, y.toInt() + half)
        icon.draw(canvas)
    }

    private fun write(canvas: Canvas, what: String, x: Float, y: Float, size: Float, color: Int, face: Typeface) {
        text.textSize = dp(size)
        text.color = color
        text.typeface = face
        canvas.drawText(what, x, y - (text.ascent() + text.descent()) / 2, text)
    }

    override fun onDraw(canvas: Canvas) {
        canvas.drawColor(board)
        drawStrip(canvas)
        val talking = voice != Voice.OFF
        if (talking) canvas.saveLayerAlpha(0f, stripHeight, width.toFloat(), height.toFloat(), 70)
        for (row in if (talking) rows.dropLast(1) else rows) for (key in row) drawKey(canvas, key)
        if (talking) {
            canvas.restore()
            drawVoice(canvas)
        } else {
            for (finger in fingers) drawPopup(canvas, finger)
        }
        if (voice == Voice.WRITING) postInvalidateOnAnimation()
    }

    private fun drawStrip(canvas: Canvas) {
        val y = stripHeight / 2 + dp(1f)
        val talking = voice != Voice.OFF
        if (voice == Voice.LATCHED) draw(canvas, cross, iconWidth / 2, y, 22f, ink)
        if (!talking) draw(canvas, gear, iconWidth / 2, y, 21f, sub)
        if (!talking && news) {
            fill.color = violet
            canvas.drawCircle(iconWidth / 2 + dp(10f), y - dp(10f), dp(4f), fill)
        }
        if (!talking) draw(canvas, mic, width - iconWidth / 2, y, 22f, if (canTalk) accent else (sub and 0x55FFFFFF))
        note?.let {
            write(canvas, it, width / 2f, y, 15f, if (canUndo) accent else sub, medium)
            return
        }
        if (words.isEmpty()) return
        val cell = wordWidth()
        words.forEachIndexed { i, word ->
            val x = iconWidth + cell * (i + 0.5f)
            text.textSize = dp(17f)
            text.typeface = if (i == bold) medium else regular
            // Long words get smaller, then lose their beginning.
            val room = cell - dp(12f)
            val size = (17f * room / max(text.measureText(word), 1f)).coerceIn(12f, 17f)
            text.textSize = dp(size)
            var shown = word
            while (text.measureText(shown) > room && shown.length > 4) shown = "…" + shown.drop(2)
            write(canvas, shown, x, y, size, if (i == bold) accent else ink, text.typeface)
            if (i > 0) {
                fill.color = sub and 0x40FFFFFF
                val line = iconWidth + cell * i
                canvas.drawRect(line - dp(0.5f), y - dp(9f), line + dp(0.5f), y + dp(9f), fill)
            }
        }
    }

    private fun drawKey(canvas: Canvas, key: Key) {
        val down = fingers.any { it.key === key }
        val gapX = dp(2.6f)
        val gapY = dp(if (landscape) 3f else 5f)
        box.set(key.left + gapX, key.top + gapY, key.right - gapX, key.bottom - gapY)
        val quiet = key.kind != Kind.TEXT && key.kind != Kind.SPACE
        fill.color = when {
            key.kind == Kind.ENTER -> violet
            down -> pressed
            quiet -> quietKey
            else -> keyColor
        }
        canvas.drawRoundRect(box, dp(8f), dp(8f), fill)
        val x = box.centerX()
        val y = box.centerY()
        when (key.kind) {
            Kind.TEXT -> {
                val upper = shift != Shift.OFF && key.isLetter
                val shown = if (!upper) key.text else if (key.text == "i") "İ" else key.text.uppercase(TURKISH)
                val nudge = if (key.hint != null) dp(2f) else 0f
                write(canvas, shown, x, y + nudge, if (key.isLetter) 23f else 21f, ink, regular)
                key.hint?.let {
                    write(canvas, it.toString(), box.right - dp(7f), box.top + dp(9f), 10f, sub, regular)
                }
            }

            Kind.SPACE -> {
                if (canTalk) {
                    val label = context.getString(R.string.talk)
                    text.textSize = dp(13f)
                    text.typeface = regular
                    val wide = text.measureText(label)
                    if (wide + dp(24f) < box.width()) {
                        draw(canvas, mic, x - wide / 2 - dp(3f), y, 14f, sub)
                        write(canvas, label, x + dp(8f), y, 13f, sub, regular)
                    } else {
                        draw(canvas, mic, x, y, 16f, sub)
                    }
                }
            }

            Kind.SHIFT -> draw(
                canvas, if (shift == Shift.LOCKED) lock else icons.getValue(Kind.SHIFT), x, y, 22f,
                if (shift == Shift.OFF) ink else accent,
            )

            Kind.BACKSPACE -> draw(canvas, icons.getValue(key.kind), x, y, 22f, ink)
            Kind.ENTER -> draw(canvas, enterIcon(), x, y, 21f, onViolet)
            else -> write(canvas, key.text, x, y, 15f, ink, medium)
        }
    }

    private fun enterIcon() = when (enterAction) {
        EditorInfo.IME_ACTION_SEND -> send
        EditorInfo.IME_ACTION_SEARCH -> search
        EditorInfo.IME_ACTION_DONE -> check
        EditorInfo.IME_ACTION_GO, EditorInfo.IME_ACTION_NEXT -> forward
        else -> enter
    }

    private fun choiceWidth() = max(unit, dp(38f))

    /** The letter under the finger, above it; or the choices of a long press. */
    private fun drawPopup(canvas: Canvas, finger: Finger) {
        val key = finger.key
        if (key.kind != Kind.TEXT) return
        val choices = finger.choices ?: key.text
        val cell = if (finger.choices != null) choiceWidth() else key.right - key.left + dp(6f)
        val high = dp(50f)
        val left = if (finger.choices != null) {
            finger.choicesLeft
        } else {
            ((key.left + key.right - cell) / 2).coerceIn(dp(2f), width - cell - dp(2f))
        }
        val top = max(key.top - high + dp(2f), 0f)
        box.set(left, top, left + cell * choices.length, top + high)
        fill.color = keyColor
        fill.setShadowLayer(dp(5f), 0f, dp(1.5f), 0x40000000)
        canvas.drawRoundRect(box, dp(10f), dp(10f), fill)
        fill.clearShadowLayer()
        choices.forEachIndexed { i, c ->
            val chosen = finger.choices != null && i == finger.choice
            val x = left + cell * (i + 0.5f)
            if (chosen) {
                fill.color = violet
                box.set(x - cell / 2 + dp(3f), top + dp(3f), x + cell / 2 - dp(3f), top + high - dp(3f))
                canvas.drawRoundRect(box, dp(8f), dp(8f), fill)
            }
            val shown = if (shift != Shift.OFF && c.isLetter()) {
                if (c == 'i') "İ" else c.toString().uppercase(TURKISH)
            } else {
                c.toString()
            }
            write(canvas, shown, x, top + high / 2, 27f, if (chosen) onViolet else ink, regular)
        }
    }

    /** The space bar grows over the row and shows the voice: the newest sound
     * in the middle, running out to both sides as in the app's mark. */
    private fun drawVoice(canvas: Canvas) {
        val space = rows.last().first { it.kind == Kind.SPACE }
        box.set(side + dp(3f), space.top - dp(8f), width - side - dp(3f), space.bottom - dp(4f))
        fill.color = violet
        val radius = box.height() / 2
        canvas.drawRoundRect(box, radius, radius, fill)
        fill.color = onViolet
        val y = box.centerY()
        val tall = box.height() * 0.62f
        val reach = box.width() / 2 - radius
        val middle = box.centerX()
        val bar = dp(4.5f)
        val time = SystemClock.uptimeMillis() / 160f
        for (i in levels.indices) {
            val offset = i * dp(9.5f)
            if (offset > reach) break
            val level = if (voice == Voice.WRITING) 0.16f + 0.14f * sin(time - i * 0.6f) else levels[i]
            val half = max(bar, level * tall) / 2
            for (x in if (i == 0) floatArrayOf(middle) else floatArrayOf(middle - offset, middle + offset)) {
                box.set(x - bar / 2, y - half, x + bar / 2, y + half)
                canvas.drawRoundRect(box, bar / 2, bar / 2, fill)
            }
        }
    }

    // ---------------------------------------------------------- TalkBack

    /** Keys and strip as buttons for screen readers: keys from 0, then the
     * two buttons and the suggestions. */
    private val touch = object : ExploreByTouchHelper(this) {
        private fun keys() = rows.flatten()

        override fun getVirtualViewAt(x: Float, y: Float): Int {
            if (y >= stripHeight) return keys().indexOf(keyAt(x, y))
            return when {
                x < iconWidth -> LEFT
                x > width - iconWidth -> MIC
                words.isEmpty() -> INVALID_ID
                else -> WORDS + ((x - iconWidth) / wordWidth()).toInt()
                    .coerceIn(0, words.lastIndex)
            }
        }

        override fun getVisibleVirtualViews(ids: MutableList<Int>) {
            ids += LEFT
            words.indices.mapTo(ids) { WORDS + it }
            if (canTalk) ids += MIC
            ids += keys().indices
        }

        override fun onPopulateNodeForVirtualView(id: Int, node: AccessibilityNodeInfoCompat) {
            val cell = wordWidth()
            val key = keys().getOrNull(id)
            val bounds = when {
                key != null -> Rect(key.left.toInt(), key.top.toInt(), key.right.toInt(), key.bottom.toInt())
                id == LEFT -> Rect(0, 0, iconWidth.toInt(), stripHeight.toInt())
                id == MIC -> Rect((width - iconWidth).toInt(), 0, width, stripHeight.toInt())
                else -> {
                    val left = (iconWidth + cell * (id - WORDS)).toInt()
                    Rect(left, 0, left + cell.toInt(), stripHeight.toInt())
                }
            }
            node.contentDescription = when {
                key != null -> describe(key)
                id == LEFT -> context.getString(
                    when {
                        voice == Voice.LATCHED -> R.string.key_cancel
                        news -> R.string.key_settings_update
                        else -> R.string.key_settings
                    }
                )
                id == MIC -> context.getString(R.string.key_talk)
                else -> words.getOrNull(id - WORDS) ?: ""
            }
            node.className = "android.widget.Button"
            node.addAction(AccessibilityNodeInfoCompat.ACTION_CLICK)
            @Suppress("DEPRECATION")
            node.setBoundsInParent(bounds)
        }

        override fun onPerformActionForVirtualView(id: Int, action: Int, arguments: Bundle?): Boolean {
            if (action != AccessibilityNodeInfoCompat.ACTION_CLICK) return false
            val key = keys().getOrNull(id)
            when {
                id == LEFT -> if (voice == Voice.LATCHED) cancelTalk() else listener.onSettings()
                voice == Voice.LATCHED -> endTalk()
                key != null -> {
                    down(FAKE, (key.left + key.right) / 2, (key.top + key.bottom) / 2)
                    fingers.find { it.id == FAKE }?.let(::up)
                }

                id == MIC -> startTalk(Voice.LATCHED)
                id - WORDS in words.indices -> listener.onSuggestion(id - WORDS)
            }
            sendEventForVirtualView(id, AccessibilityEvent.TYPE_VIEW_CLICKED)
            return true
        }
    }

    init {
        ViewCompat.setAccessibilityDelegate(this, touch)
    }

    override fun dispatchHoverEvent(event: MotionEvent) =
        touch.dispatchHoverEvent(event) || super.dispatchHoverEvent(event)

    private fun describe(key: Key): String = when (key.kind) {
        Kind.TEXT -> key.text
        Kind.SHIFT -> context.getString(R.string.key_shift)
        Kind.BACKSPACE -> context.getString(R.string.key_backspace)
        Kind.SPACE -> context.getString(R.string.key_space)
        Kind.ENTER -> context.getString(R.string.key_enter)
        Kind.SYMBOLS, Kind.MORE_SYMBOLS -> context.getString(R.string.key_symbols)
        Kind.LETTERS -> context.getString(R.string.key_letters)
    }

    private companion object {
        val TURKISH: Locale = Locale.forLanguageTag("tr")
        /** Settings, or the cross while listening. */
        const val LEFT = 1000
        const val MIC = 1001
        const val WORDS = 1002
        const val FAKE = -7
    }
}
