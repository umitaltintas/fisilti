package com.umitaltintas.fisilti

import android.content.Context

class Settings(context: Context) {
    private val store = context.getSharedPreferences("settings", Context.MODE_PRIVATE)

    /** Keys of their own for ç, ğ, ı, ö, ş, ü. */
    var turkishKeys: Boolean
        get() = store.getBoolean("turkish_keys", false)
        set(value) = store.edit().putBoolean("turkish_keys", value).apply()

    var correct: Boolean
        get() = store.getBoolean("correct", true)
        set(value) = store.edit().putBoolean("correct", value).apply()

    var vibrate: Boolean
        get() = store.getBoolean("vibrate", true)
        set(value) = store.edit().putBoolean("vibrate", value).apply()
}
