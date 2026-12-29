package com.umitaltintas.fisilti

enum class Kind { TEXT, SHIFT, BACKSPACE, SPACE, ENTER, SYMBOLS, MORE_SYMBOLS, LETTERS }

/** A key; [more] are the characters behind a long press. */
class Key(val kind: Kind, val text: String = "", val width: Float = 1f, val more: String = "") {
    // Set when laid out, in pixels; without the gaps between keys.
    var left = 0f
    var top = 0f
    var right = 0f
    var bottom = 0f

    /** Shown small in the corner. */
    val hint: Char? = more.lastOrNull()?.takeIf { it.isDigit() }
    val isLetter = kind == Kind.TEXT && text[0].isLetter()
}

enum class Page { LETTERS, SYMBOLS, MORE_SYMBOLS }

/** What the enter key and the marks around the space bar are for. */
enum class Field { TEXT, EMAIL, URL }

fun rows(page: Page, turkishKeys: Boolean, field: Field): List<List<Key>> {
    val shift = Key(Kind.SHIFT, width = 1.5f)
    val backspace = Key(Kind.BACKSPACE, width = 1.5f)
    val bottom = listOf(
        if (page == Page.LETTERS) Key(Kind.SYMBOLS, "?123", 1.5f) else Key(Kind.LETTERS, "ABC", 1.5f),
        when (field) {
            Field.TEXT -> Key(Kind.TEXT, ",", more = "'\"-:;")
            Field.EMAIL -> Key(Kind.TEXT, "@", more = "_-")
            Field.URL -> Key(Kind.TEXT, "/", more = "-_:")
        },
        Key(Kind.SPACE, width = 5f),
        Key(Kind.TEXT, ".", more = "?!…"),
        Key(Kind.ENTER, width = 1.5f),
    )
    return when (page) {
        Page.LETTERS -> if (turkishKeys) {
            listOf(
                keys("qwertyuıopğü", mapOf('e' to "é", 'u' to "û")) { "1234567890".getOrNull(it) },
                keys("asdfghjklşi", mapOf('a' to "â", 'i' to "î")),
                listOf(shift) + keys("zxcvbnmöç") + backspace,
            )
        } else {
            listOf(
                keys("qwertyuiop", mapOf('u' to "üû", 'i' to "ıî", 'o' to "ö", 'e' to "é")) {
                    "1234567890"[it]
                },
                keys("asdfghjkl", mapOf('a' to "â", 's' to "ş", 'g' to "ğ")),
                listOf(shift) + keys("zxcvbnm", mapOf('c' to "ç")) + backspace,
            )
        }

        Page.SYMBOLS -> listOf(
            keys("1234567890"),
            keys("@#₺_&-+()/", mapOf('₺' to "\$€£", '-' to "–—", '(' to "[{<", ')' to "]}>", '/' to "\\|")),
            listOf(Key(Kind.MORE_SYMBOLS, "=\\<", 1.5f)) +
                keys("*\"':;!?", mapOf('"' to "“”„", '\'' to "‘’`")) + backspace,
        )

        Page.MORE_SYMBOLS -> listOf(
            keys("~`|•√π÷×§∆"),
            keys("€\$£¢^°={}\\"),
            listOf(Key(Kind.SYMBOLS, "?123", 1.5f)) + keys("%©®™[]<", emptyMap()) +
                Key(Kind.TEXT, ">") + Key(Kind.BACKSPACE, width = 1.5f),
        )
    } + listOf(bottom)
}

private fun keys(
    letters: String,
    more: Map<Char, String> = emptyMap(),
    digit: (Int) -> Char? = { null },
) = letters.mapIndexed { i, c ->
    Key(Kind.TEXT, c.toString(), more = (more[c] ?: "") + (digit(i) ?: ""))
}
