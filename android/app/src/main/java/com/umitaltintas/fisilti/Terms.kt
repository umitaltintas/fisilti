package com.umitaltintas.fisilti

import android.content.Context
import java.util.Locale

/** The user's terms: names and technical words the engine should favour. */
class Terms(private val context: Context) {
    private val store = context.getSharedPreferences("terms", Context.MODE_PRIVATE)

    var all: List<String>
        get() = (store.getString("all", "") ?: "").lines().filter { it.isNotBlank() }
        private set(value) = store.edit().putString("all", value.joinToString("\n")).apply()

    /** One per line, as the engine takes them. */
    fun joined(): String = store.getString("all", "") ?: ""

    /** Adds the terms that are not there yet, newest first. */
    fun add(terms: List<String>) {
        val known = all.mapTo(HashSet(), ::fold)
        val new = terms.map { it.trim().replace(Regex("\\s+"), " ").take(MAX_LENGTH) }
            .filter { it.isNotEmpty() && known.add(fold(it)) }
        if (new.isNotEmpty()) all = new + all
    }

    fun remove(term: String) {
        all = all - term
    }

    /** The desktop app's developer pack (src/lib/developerTerms.ts). */
    fun missingDeveloperTerms(): List<String> {
        val known = all.mapTo(HashSet(), ::fold)
        return context.assets.open("developer_terms.txt").bufferedReader().readLines()
            .filter { it.isNotBlank() && fold(it) !in known }
    }

    companion object {
        const val MAX_LENGTH = 60
        private val TURKISH = Locale.forLanguageTag("tr")
        private fun fold(term: String) = term.lowercase(TURKISH)
    }
}
