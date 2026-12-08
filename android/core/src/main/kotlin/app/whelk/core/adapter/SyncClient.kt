package app.whelk.core.adapter

import app.whelk.core.storage.SecretStore
import app.whelk.core.storage.ServerConfig
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import uniffi.whelk_core.HubCall
import uniffi.whelk_core.HubQuery
import uniffi.whelk_core.SlotAnswer
import uniffi.whelk_core.hubWireRequest
import uniffi.whelk_core.syncActivity
import uniffi.whelk_core.syncActivityCall
import uniffi.whelk_core.syncBatchCall
import uniffi.whelk_core.syncCloseLinkCall
import uniffi.whelk_core.syncCreateLinkCall
import uniffi.whelk_core.syncCursor
import uniffi.whelk_core.syncGetSlotCall
import uniffi.whelk_core.syncLink
import uniffi.whelk_core.syncListCall
import uniffi.whelk_core.syncPageLimit
import uniffi.whelk_core.syncPutSlotCall
import uniffi.whelk_core.syncSegmentCall
import uniffi.whelk_core.syncSegments
import uniffi.whelk_core.syncSlot

data class SyncStoredSegment(
    val cursor: Long,
    val conversationTag: String,
    val deviceTag: String,
    val seq: Long,
    val sealed: ByteArray,
) {
    override fun equals(other: Any?): Boolean {
        if (this === other) return true
        if (other !is SyncStoredSegment) return false
        return cursor == other.cursor &&
            conversationTag == other.conversationTag &&
            deviceTag == other.deviceTag &&
            seq == other.seq &&
            sealed.contentEquals(other.sealed)
    }

    override fun hashCode(): Int {
        var result = cursor.hashCode()
        result = 31 * result + conversationTag.hashCode()
        result = 31 * result + deviceTag.hashCode()
        result = 31 * result + seq.hashCode()
        result = 31 * result + sealed.contentHashCode()
        return result
    }
}

class SyncClient(
    private val secrets: SecretStore,
) {
    suspend fun postSegment(
        server: ServerConfig,
        space: String,
        conversationTag: String,
        deviceTag: String,
        seq: Long,
        sealed: ByteArray,
    ): Long =
        parseCursor(send(server, syncSegmentCall(space, conversationTag, deviceTag, seq.toULong(), sealed)))
            ?: throw AdapterException(AdapterError.ServerAnswerUnreadable)

    suspend fun postBatch(
        server: ServerConfig,
        space: String,
        body: String,
    ) {
        send(server, syncBatchCall(space, body))
    }

    suspend fun listSegments(
        server: ServerConfig,
        space: String,
        since: Long,
        limit: Int = syncPageLimit().toInt(),
        waitMillis: Long = 0,
    ): Pair<List<SyncStoredSegment>, Long> {
        val call = syncListCall(space, since.toULong(), limit.toUInt())
        val waiting = waitMillis > 0
        if (waiting) {
            call.query = call.query + HubQuery("wait", waitMillis.toString())
        }
        val readTimeout =
            if (waiting) {
                (waitMillis + LONG_POLL_SLACK_MILLIS).toInt()
            } else {
                HttpConnections.REQUEST_TIMEOUT_MILLIS
            }
        return parseSegments(send(server, call, readTimeout))
            ?: throw AdapterException(AdapterError.ServerAnswerUnreadable)
    }

    suspend fun createLink(server: ServerConfig): String =
        syncLink(send(server, syncCreateLinkCall())) ?: throw AdapterException(AdapterError.ServerAnswerUnreadable)

    suspend fun putSlot(
        server: ServerConfig,
        link: String,
        slot: String,
        data: ByteArray,
    ) {
        send(server, syncPutSlotCall(link, slot, data))
    }

    suspend fun getSlot(
        server: ServerConfig,
        link: String,
        slot: String,
    ): ByteArray? =
        parseSlot(send(server, syncGetSlotCall(link, slot))).getOrElse {
            throw AdapterException(AdapterError.ServerAnswerUnreadable)
        }

    suspend fun closeLink(
        server: ServerConfig,
        link: String,
    ) {
        send(server, syncCloseLinkCall(link))
    }

    suspend fun activity(server: ServerConfig): Boolean =
        syncActivity(send(server, syncActivityCall())) ?: throw AdapterException(AdapterError.ServerAnswerUnreadable)

    private suspend fun send(
        server: ServerConfig,
        call: HubCall,
        readTimeoutMillis: Int = HttpConnections.REQUEST_TIMEOUT_MILLIS,
    ): String =
        withContext(Dispatchers.IO) {
            val token = secrets.apiKey(server.id)?.takeIf { it.isNotEmpty() }
            val connection =
                HttpConnections.open(hubWireRequest(server.baseUrl.trim(), call, token), readTimeoutMillis)
            try {
                val status = connection.responseCode
                if (status !in 200..299) {
                    throw AdapterException(
                        AdapterError.Http(status, connection.errorStream?.readBytes()?.decodeToString()),
                    )
                }
                connection.inputStream.readBytes().decodeToString()
            } finally {
                connection.disconnect()
            }
        }

    companion object {
        private const val LONG_POLL_SLACK_MILLIS = 15_000L

        internal fun parseCursor(body: String): Long? = syncCursor(body)?.toLong()

        internal fun parseLink(body: String): String? = syncLink(body)

        internal fun parseSlot(body: String): Result<ByteArray?> =
            when (val answer = syncSlot(body)) {
                is SlotAnswer.Filled -> Result.success(answer.data)
                is SlotAnswer.Empty -> Result.success(null)
                is SlotAnswer.Unreadable -> Result.failure(IllegalStateException("the slot answer is unreadable"))
            }

        internal fun parseSegments(body: String): Pair<List<SyncStoredSegment>, Long>? =
            syncSegments(body)?.let { page ->
                page.segments.map {
                    SyncStoredSegment(it.cursor.toLong(), it.conversationTag, it.deviceTag, it.seq.toLong(), it.sealed)
                } to page.next.toLong()
            }
    }
}
