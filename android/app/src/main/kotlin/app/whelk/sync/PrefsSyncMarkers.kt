package app.whelk.sync

import android.content.Context
import app.whelk.core.sync.SyncMarkers

class PrefsSyncMarkers(
    context: Context,
) : SyncMarkers {
    private val prefs = context.applicationContext.getSharedPreferences(PREFS, Context.MODE_PRIVATE)

    override suspend fun get(key: String): String? = prefs.getString(key, null)

    override suspend fun put(
        key: String,
        value: String,
    ) {
        prefs.edit().putString(key, value).apply()
    }

    private companion object {
        const val PREFS = "whelk.sync.markers"
    }
}
