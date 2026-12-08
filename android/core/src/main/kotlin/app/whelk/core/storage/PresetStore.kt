package app.whelk.core.storage

import app.whelk.core.sync.SyncedPresets
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import uniffi.whelk_core.PresetOrigin
import uniffi.whelk_core.SharedPreset
import uniffi.whelk_core.decodePreset
import uniffi.whelk_core.encodePreset
import uniffi.whelk_core.presetOriginWire
import uniffi.whelk_core.repairPresetStamp
import uniffi.whelk_core.stampPreset
import uniffi.whelk_record.PresetRow
import java.util.UUID

data class Preset(
    val id: String = UUID.randomUUID().toString(),
    val name: String,
    val systemPrompt: String = "",
    val serverId: String? = null,
    val modelId: String? = null,
    val connectorIds: List<String> = emptyList(),
    val author: String? = null,
    val createdAt: Long = System.currentTimeMillis(),
    val origin: String? = null,
    val fingerprint: String? = null,
    val signedBy: String? = null,
    val signature: String? = null,
    val exportedAt: Long? = null,
)

class PresetStore(
    private val record: WhelkRecord,
) : SyncedPresets {
    private val store get() = record.store

    var onChange: (() -> Unit)? = null

    override suspend fun presets(): List<Preset> = withContext(Dispatchers.IO) { store.presets().map { it.preset() } }

    override suspend fun preset(id: String): Preset? = withContext(Dispatchers.IO) { store.preset(id)?.preset() }

    override suspend fun save(preset: Preset) {
        withContext(Dispatchers.IO) { store.savePreset(preset.row()) }
        onChange?.invoke()
    }

    private suspend fun recordStamp(
        id: String,
        stamped: SharedPreset,
    ) {
        withContext(Dispatchers.IO) { store.recordPresetStamp(id, stamped) }
        onChange?.invoke()
    }

    override suspend fun delete(id: String) {
        withContext(Dispatchers.IO) {
            store.deletePreset(id)
        }
        onChange?.invoke()
    }

    suspend fun sharable(): List<SharedPreset> = presets().map { stampedForSharing(it) }

    private suspend fun stampedForSharing(preset: Preset): SharedPreset {
        val stamped = preset.sharedForExport()
        if (preset.fingerprint == null && stamped.fingerprint != null) {
            recordStamp(preset.id, stamped)
        }
        return stamped
    }

    suspend fun exportText(preset: Preset): String = encodePreset(stampedForSharing(preset))

    suspend fun import(
        text: String,
        arrivedAs: PresetOrigin,
    ): PresetImport {
        val decoded = decodePreset(text)
        val shared = decoded.preset ?: return PresetImport(null, decoded.problem)
        return PresetImport(importShared(shared, arrivedAs), null)
    }

    suspend fun importShared(
        shared: SharedPreset,
        arrivedAs: PresetOrigin,
    ): Preset {
        val arriving = repairPresetStamp(shared) ?: shared
        val preset =
            Preset(
                name = arriving.name,
                systemPrompt = arriving.systemPrompt,
                serverId = null,
                modelId = arriving.modelId,
                connectorIds = arriving.connectorIds,
                author = arriving.author,
                origin = presetOriginWire(arrivedAs),
                fingerprint = arriving.fingerprint,
                signedBy = arriving.signedBy,
                signature = arriving.signature,
                exportedAt = arriving.exportedAt.takeIf { arriving.fingerprint != null },
            )
        save(preset)
        return preset
    }
}

private fun Preset.row(): PresetRow =
    PresetRow(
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

private fun PresetRow.preset(): Preset =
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

data class PresetImport(
    val preset: Preset?,
    val problem: uniffi.whelk_core.PresetProblem?,
)

fun Preset.shared(): SharedPreset =
    SharedPreset(
        version = 1u,
        name = name,
        systemPrompt = systemPrompt,
        modelId = modelId,
        connectorIds = connectorIds,
        author = author,
        exportedAt = exportedAt ?: (System.currentTimeMillis() / 1000),
        origin = origin,
        fingerprint = fingerprint,
        signedBy = signedBy,
        signature = signature,
    )

fun Preset.sharedForExport(): SharedPreset =
    shared().let {
        if (fingerprint == null && (origin == null || origin == PresetArrival.HAND_MADE)) {
            stampPreset(it, PresetOrigin.HAND_MADE)
        } else {
            it
        }
    }
