package app.whelk.ui.sync

internal object LinkId {
    fun normalize(raw: String): String? = raw.trim().takeIf { it.isNotEmpty() }
}
