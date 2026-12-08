package app.whelk.core.sync

import app.whelk.core.storage.Preset
import app.whelk.core.storage.ServerConfig
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import uniffi.whelk_core.FieldWrite
import uniffi.whelk_core.SyncedPreset
import uniffi.whelk_core.SyncedSetting
import uniffi.whelk_core.SyncedState
import uniffi.whelk_core.SyncedTitle
import uniffi.whelk_core.encodeFieldWrite
import uniffi.whelk_core.syncFieldsConversation
import uniffi.whelk_core.syncFieldsMerge
import uniffi.whelk_core.syncFieldsNote
import uniffi.whelk_core.syncFieldsState
import uniffi.whelk_core.syncFieldsUnpushed
import uniffi.whelk_core.syncedSettingKeys

interface SyncedSettings {
    fun syncedValue(key: String): String?

    fun applySynced(
        key: String,
        value: String,
    )
}

interface SyncedPresets {
    suspend fun presets(): List<Preset>

    suspend fun preset(id: String): Preset?

    suspend fun save(preset: Preset)

    suspend fun delete(id: String)
}

interface SyncedTitles {
    suspend fun titles(): List<SyncedTitle>

    suspend fun applyTitle(
        conversationId: String,
        title: String,
    )
}

class FieldSync(
    private val presets: SyncedPresets,
    private val settings: SyncedSettings,
    private val markers: SyncMarkers,
    private val titles: SyncedTitles,
) {
    private val mutex = Mutex()

    suspend fun note(
        device: String,
        now: Long = System.currentTimeMillis(),
    ) = mutex.withLock {
        val ledger = markers.get(LEDGER) ?: ""
        syncFieldsNote(ledger, state(), now, device)?.let { markers.put(LEDGER, it) }
    }

    suspend fun push(
        engine: SyncEngine,
        server: ServerConfig,
        syncKey: ByteArray,
        device: String,
        space: String,
    ) {
        val marker = "sync.fields.pushed.$space"
        val pushedThrough = markers.get(marker)?.toULongOrNull() ?: 0UL
        val writes = syncFieldsUnpushed(markers.get(LEDGER) ?: "", device, pushedThrough)
        val highest = writes.maxOfOrNull { it.seq } ?: return
        engine.push(
            server,
            syncKey,
            syncFieldsConversation(),
            device,
            writes.map { it.seq.toLong() to encodeFieldWrite(it) },
        )
        markers.put(marker, highest.toString())
    }

    suspend fun pending(
        device: String,
        space: String,
    ): Int {
        note(device)
        val pushedThrough = markers.get("sync.fields.pushed.$space")?.toULongOrNull() ?: 0UL
        return syncFieldsUnpushed(markers.get(LEDGER) ?: "", device, pushedThrough).size
    }

    suspend fun merge(writes: List<FieldWrite>) {
        if (writes.isEmpty()) return
        mutex.withLock {
            val next = syncFieldsMerge(markers.get(LEDGER) ?: "", writes) ?: return
            markers.put(LEDGER, next)
            apply(syncFieldsState(next))
        }
    }

    private suspend fun state(): SyncedState =
        SyncedState(
            settings =
                syncedSettingKeys().mapNotNull { key ->
                    settings.syncedValue(key)?.let { SyncedSetting(key, it) }
                },
            presets = presets.presets().map { it.synced() },
            removedPresets = emptyList(),
            titles = titles.titles(),
        )

    private suspend fun apply(state: SyncedState) {
        for (setting in state.settings) {
            if (settings.syncedValue(setting.key) != setting.value) settings.applySynced(setting.key, setting.value)
        }
        for (synced in state.presets) {
            val held = presets.preset(synced.id)
            val record = synced.local(held?.serverId)
            if (held != record) presets.save(record)
        }
        for (id in state.removedPresets) {
            if (presets.preset(id) != null) presets.delete(id)
        }
        for (synced in state.titles) {
            titles.applyTitle(synced.conversationId, synced.title)
        }
    }

    private fun Preset.synced() =
        SyncedPreset(
            id = id,
            name = name,
            systemPrompt = systemPrompt,
            modelId = modelId,
            connectorIds = connectorIds,
            author = author,
            createdAt = createdAt,
            origin = origin,
            fingerprint = fingerprint,
            signedBy = signedBy,
            signature = signature,
            exportedAt = exportedAt,
        )

    private fun SyncedPreset.local(serverId: String?) =
        Preset(
            id = id,
            name = name,
            systemPrompt = systemPrompt,
            serverId = serverId,
            modelId = modelId,
            connectorIds = connectorIds,
            author = author,
            createdAt = createdAt,
            origin = origin,
            fingerprint = fingerprint,
            signedBy = signedBy,
            signature = signature,
            exportedAt = exportedAt,
        )

    companion object {
        const val LEDGER = "sync.fields"

        fun isFieldSegment(segment: PulledSegment) = segment.conversation == syncFieldsConversation()
    }
}
