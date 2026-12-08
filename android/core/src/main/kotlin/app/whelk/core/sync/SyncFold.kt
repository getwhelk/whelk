package app.whelk.core.sync

import app.whelk.core.storage.ConversationStore
import app.whelk.core.storage.RemoteEvent
import app.whelk.core.storage.ServerConfig
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import uniffi.whelk_core.FieldWrite
import uniffi.whelk_core.decodeFieldWrite
import uniffi.whelk_core.syncSpaceId

interface SyncMarkers {
    suspend fun get(key: String): String?

    suspend fun put(
        key: String,
        value: String,
    )
}

class SyncFold(
    private val store: ConversationStore,
    private val engine: SyncEngine,
    private val fields: FieldSync,
) {
    @Serializable
    private data class Body(
        val t: Long,
        val type: String,
        val payload: String,
        val chain: String,
    )

    suspend fun syncAll(
        server: ServerConfig,
        syncKey: ByteArray,
        device: String,
        markers: SyncMarkers,
    ) {
        val space = syncSpaceId(syncKey) ?: throw SyncKeyInvalidException()
        fields.note(device)
        fields.push(engine, server, syncKey, device, space)
        for (conversation in store.all()) {
            pushConversation(server, syncKey, device, space, conversation.id, markers)
        }
        pullSpace(server, syncKey, space, markers)
    }

    suspend fun pushAll(
        server: ServerConfig,
        syncKey: ByteArray,
        device: String,
        markers: SyncMarkers,
    ): Int {
        val space = syncSpaceId(syncKey) ?: throw SyncKeyInvalidException()
        fields.note(device)
        fields.push(engine, server, syncKey, device, space)
        for (conversation in store.all()) {
            pushConversation(server, syncKey, device, space, conversation.id, markers)
        }
        return pendingToSend(syncKey, device, markers)
    }

    suspend fun catchUp(
        server: ServerConfig,
        syncKey: ByteArray,
        markers: SyncMarkers,
    ): Int {
        val space = syncSpaceId(syncKey) ?: throw SyncKeyInvalidException()
        return pullSpace(server, syncKey, space, markers)
    }

    suspend fun pullOnce(
        server: ServerConfig,
        syncKey: ByteArray,
        markers: SyncMarkers,
        waitMillis: Long,
    ): Int {
        val space = syncSpaceId(syncKey) ?: throw SyncKeyInvalidException()
        return pullPage(server, syncKey, space, markers, waitMillis).first
    }

    suspend fun pendingToSend(
        syncKey: ByteArray,
        device: String,
        markers: SyncMarkers,
    ): Int {
        val space = syncSpaceId(syncKey) ?: throw SyncKeyInvalidException()
        var pending = fields.pending(device, space)
        for (conversation in store.all()) {
            val through = markers.get("sync.pushed.$space.${conversation.id}")?.toLongOrNull() ?: -1L
            pending += store.eventsToPush(conversation.id, device, through).size
        }
        return pending
    }

    private suspend fun pushConversation(
        server: ServerConfig,
        syncKey: ByteArray,
        device: String,
        space: String,
        conversation: String,
        markers: SyncMarkers,
    ) {
        val marker = "sync.pushed.$space.$conversation"
        val pushedThrough = markers.get(marker)?.toLongOrNull() ?: -1L
        val events = mutableListOf<Pair<Long, ByteArray>>()
        var highest = pushedThrough
        for (row in store.eventsToPush(conversation, device, pushedThrough)) {
            val body = Body(t = row.timestampMillis, type = row.typeTag, payload = row.payload, chain = row.chain)
            events.add(row.seq to Json.encodeToString(Body.serializer(), body).encodeToByteArray())
            highest = maxOf(highest, row.seq)
        }
        if (events.isEmpty()) return
        engine.push(server, syncKey, conversation, device, events)
        markers.put(marker, highest.toString())
    }

    private suspend fun pullSpace(
        server: ServerConfig,
        syncKey: ByteArray,
        space: String,
        markers: SyncMarkers,
    ): Int {
        var applied = 0
        while (true) {
            val (count, more) = pullPage(server, syncKey, space, markers, 0)
            applied += count
            if (!more) break
        }
        return applied
    }

    private suspend fun pullPage(
        server: ServerConfig,
        syncKey: ByteArray,
        space: String,
        markers: SyncMarkers,
        waitMillis: Long,
    ): Pair<Int, Boolean> {
        val cursorKey = "sync.cursor.$space"
        val cursor = markers.get(cursorKey)?.toLongOrNull() ?: 0L
        val (segments, next) = engine.pull(server, syncKey, cursor, PAGE, waitMillis)
        if (segments.isEmpty()) {
            if (next != cursor) markers.put(cursorKey, next.toString())
            return 0 to false
        }
        val writes = mutableListOf<FieldWrite>()
        val events = mutableListOf<RemoteEvent>()
        for (segment in segments) {
            if (FieldSync.isFieldSegment(segment)) {
                decodeFieldWrite(segment.plaintext, segment.device, segment.seq.toULong())?.let { writes.add(it) }
                continue
            }
            val body =
                runCatching {
                    Json.decodeFromString(Body.serializer(), segment.plaintext.decodeToString())
                }.getOrNull() ?: continue
            events.add(
                RemoteEvent(
                    conversationId = segment.conversation,
                    device = segment.device,
                    seq = segment.seq,
                    timestampMillis = body.t,
                    typeTag = body.type,
                    payload = body.payload,
                    chain = body.chain,
                ),
            )
        }
        store.applyRemoteEvents(events)
        fields.merge(writes)
        markers.put(cursorKey, next.toString())
        return segments.size to (segments.size >= PAGE && next != cursor)
    }

    private companion object {
        const val PAGE = 500
    }
}
