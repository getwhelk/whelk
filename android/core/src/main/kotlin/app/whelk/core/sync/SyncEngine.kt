package app.whelk.core.sync

import app.whelk.core.adapter.AdapterError
import app.whelk.core.adapter.AdapterException
import app.whelk.core.adapter.SyncClient
import app.whelk.core.storage.ServerConfig
import uniffi.whelk_core.SyncPlainSegment
import uniffi.whelk_core.syncBatchRouteMissing
import uniffi.whelk_core.syncOpenSegment
import uniffi.whelk_core.syncSealPush
import uniffi.whelk_core.syncSpaceId

class SyncKeyInvalidException : Exception("the sync key must be 32 bytes")

data class PulledSegment(
    val conversation: String,
    val device: String,
    val seq: Long,
    val plaintext: ByteArray,
) {
    override fun equals(other: Any?): Boolean {
        if (this === other) return true
        if (other !is PulledSegment) return false
        return conversation == other.conversation &&
            device == other.device &&
            seq == other.seq &&
            plaintext.contentEquals(other.plaintext)
    }

    override fun hashCode(): Int {
        var result = conversation.hashCode()
        result = 31 * result + device.hashCode()
        result = 31 * result + seq.hashCode()
        result = 31 * result + plaintext.contentHashCode()
        return result
    }
}

class SyncEngine(
    private val transport: SyncClient,
) {
    suspend fun push(
        server: ServerConfig,
        syncKey: ByteArray,
        conversation: String,
        device: String,
        events: List<Pair<Long, ByteArray>>,
    ) {
        val space = syncSpaceId(syncKey) ?: throw SyncKeyInvalidException()
        val plain = events.map { (seq, plaintext) -> SyncPlainSegment(seq.toULong(), plaintext) }
        val push = syncSealPush(syncKey, conversation, device, plain) ?: throw SyncKeyInvalidException()
        var batchRoute = true
        for (batch in push.batches) {
            if (batchRoute) {
                batchRoute = postBatch(server, space, batch.body)
                if (batchRoute) continue
            }
            for (segment in batch.segments) {
                transport.postSegment(
                    server,
                    space,
                    push.route.conversationTag,
                    push.route.deviceTag,
                    segment.seq.toLong(),
                    segment.sealed,
                )
            }
        }
    }

    private suspend fun postBatch(
        server: ServerConfig,
        space: String,
        body: String,
    ): Boolean =
        try {
            transport.postBatch(server, space, body)
            true
        } catch (refused: AdapterException) {
            val error = refused.error
            if (error !is AdapterError.Http || !syncBatchRouteMissing(error.status.toUShort())) throw refused
            false
        }

    suspend fun pull(
        server: ServerConfig,
        syncKey: ByteArray,
        since: Long,
        limit: Int = 500,
        waitMillis: Long = 0,
    ): Pair<List<PulledSegment>, Long> {
        val space = syncSpaceId(syncKey) ?: throw SyncKeyInvalidException()
        val (stored, next) = transport.listSegments(server, space, since, limit, waitMillis)
        val opened =
            stored.mapNotNull { segment ->
                syncOpenSegment(
                    syncKey,
                    segment.conversationTag,
                    segment.deviceTag,
                    segment.seq.toULong(),
                    segment.sealed,
                )?.let { opened ->
                    PulledSegment(opened.conversation, opened.device, segment.seq, opened.plaintext)
                }
            }
        return opened to next
    }
}
