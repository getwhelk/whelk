package app.whelk.core.storage

import android.content.Context
import app.whelk.core.LogDecodeException
import app.whelk.core.R
import app.whelk.core.TimedSessionEvent
import app.whelk.core.event.ErrorCode
import app.whelk.core.event.QueueOutcome
import app.whelk.core.event.SessionError
import app.whelk.core.event.SessionEvent
import app.whelk.core.event.TranscriptState
import app.whelk.core.event.WhelkJson
import app.whelk.core.trace.SpeedTrace
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import kotlinx.serialization.builtins.ListSerializer
import kotlinx.serialization.builtins.serializer
import uniffi.whelk_core.ArtifactEntry
import uniffi.whelk_core.BoardCard
import uniffi.whelk_core.DocumentArtifact
import uniffi.whelk_core.ForkRefusal
import uniffi.whelk_core.ModelMetrics
import uniffi.whelk_core.Seal
import uniffi.whelk_core.SealReport
import uniffi.whelk_core.SealedRow
import uniffi.whelk_core.SessionMode
import uniffi.whelk_core.SpeakerLabels
import uniffi.whelk_core.TimedEvent
import uniffi.whelk_core.WaitingList
import uniffi.whelk_core.deliverFollowUps
import uniffi.whelk_core.sessionModeOf
import uniffi.whelk_record.AgentBinding
import uniffi.whelk_record.ArchiveImportSummary
import uniffi.whelk_record.ConversationRow
import uniffi.whelk_record.ConversationUpdate
import uniffi.whelk_record.EventCursor
import uniffi.whelk_record.ForkOutcome
import uniffi.whelk_record.NewEvent
import uniffi.whelk_record.RemoteEventRow
import uniffi.whelk_record.StoredRow
import uniffi.whelk_record.TimedNewEvent
import java.util.UUID

data class Conversation(
    val id: String = UUID.randomUUID().toString(),
    val title: String,
    val createdAt: Long = System.currentTimeMillis(),
    val updatedAt: Long = System.currentTimeMillis(),
    val pinned: Boolean = false,
    val serverId: String? = null,
    val modelId: String? = null,
    val systemPrompt: String? = null,
    val reasoningEffort: String? = null,
    val projectId: String? = null,
    val presetConnectorIds: List<String> = emptyList(),
    val agentSessionId: String? = null,
    val agentHarness: String? = null,
    val agentHost: String? = null,
    val agentWorkspace: String? = null,
    val agentCursor: Long? = null,
    val draft: String? = null,
) {
    val mode: SessionMode get() = sessionModeOf(agentSessionId != null)
    val isArmed: Boolean get() = mode == SessionMode.WORK
}

data class ServerUsage(
    val conversations: Int,
    val armed: Int,
)

interface RecordStrings {
    val untitledArtifact: String
    val speakers: SpeakerLabels
    val logUnreadable: String
}

class ContextRecordStrings(
    private val context: Context,
) : RecordStrings {
    override val untitledArtifact: String get() = context.getString(R.string.artifact_untitled)
    override val speakers: SpeakerLabels
        get() =
            SpeakerLabels(
                user = context.getString(R.string.export_speaker_you),
                assistant = context.getString(R.string.export_speaker_assistant),
                system = context.getString(R.string.export_speaker_system),
                toolResult = context.getString(R.string.export_speaker_result),
            )
    override val logUnreadable: String get() = context.getString(R.string.error_log_unreadable)
}

class ForkUnfinishedTurnException : Exception("the turn has not finished, so there is no clean cut")

class ConversationStore(
    private val record: WhelkRecord,
    private val strings: RecordStrings,
) : app.whelk.core.sync.SyncedTitles {
    override suspend fun titles(): List<uniffi.whelk_core.SyncedTitle> =
        all()
            .filter { it.title.isNotBlank() }
            .map { uniffi.whelk_core.SyncedTitle(conversationId = it.id, title = it.title) }

    override suspend fun applyTitle(
        conversationId: String,
        title: String,
    ) {
        val held = conversation(conversationId)
        if (held != null && held.title != title) setTitle(conversationId, title)
    }

    private val store get() = record.store

    var onLocalWrite: (() -> Unit)? = null

    private fun noteLocalWrite() {
        onLocalWrite?.invoke()
    }

    suspend fun create(conversation: Conversation): Conversation =
        withContext(Dispatchers.IO) {
            store.createConversation(conversation.row())
            conversation
        }.also { noteLocalWrite() }

    suspend fun update(conversation: Conversation) =
        withContext(Dispatchers.IO) {
            store.updateConversationSettings(conversation.copy(updatedAt = System.currentTimeMillis()).row())
            Unit
        }

    suspend fun setPinned(
        conversationId: String,
        pinned: Boolean,
    ) = withContext(Dispatchers.IO) { store.setPinned(conversationId, pinned) }

    suspend fun linkToProject(
        conversationId: String,
        projectId: String?,
    ) = withContext(Dispatchers.IO) { store.linkToProject(conversationId, projectId) }

    suspend fun fork(
        conversationId: String,
        afterMessageId: String,
        title: String? = null,
    ): Conversation? =
        withContext(Dispatchers.IO) {
            store.forkConversation(conversationId, afterMessageId, title).branch()
        }

    suspend fun startSealedCopy(conversationId: String): Conversation? =
        withContext(Dispatchers.IO) {
            val outcome = store.startSealedCopy(conversationId, null)
            if (outcome.refusal == ForkRefusal.TURN_UNFINISHED) null else outcome.branch()
        }

    private fun ForkOutcome.branch(): Conversation? =
        when (refusal) {
            ForkRefusal.TURN_UNFINISHED -> throw ForkUnfinishedTurnException()
            ForkRefusal.UNREADABLE_LOG -> throw LogDecodeException("whelk-record refused the event log")
            null -> conversation?.conversation()
        }

    suspend fun sealedRows(conversationId: String): List<SealedRow> =
        withContext(Dispatchers.IO) { store.sealedRows(conversationId) }

    suspend fun rawEvents(conversationId: String): List<RawEventRow> =
        withContext(Dispatchers.IO) { store.events(conversationId, null).map { it.raw() } }

    suspend fun eventsToPush(
        conversationId: String,
        device: String,
        after: Long,
    ): List<RawEventRow> =
        withContext(Dispatchers.IO) {
            store.eventsToPush(conversationId, device, after).map { it.raw() }
        }

    suspend fun applyRemoteEvent(
        conversationId: String,
        device: String,
        seq: Long,
        timestampMillis: Long,
        typeTag: String,
        payload: String,
        chain: String,
    ): Boolean =
        applyRemoteEvents(listOf(RemoteEvent(conversationId, device, seq, timestampMillis, typeTag, payload, chain))) >
            0

    suspend fun applyRemoteEvents(events: List<RemoteEvent>): Int =
        withContext(Dispatchers.IO) {
            store
                .applyRemoteEvents(
                    events.map {
                        RemoteEventRow(
                            it.conversationId,
                            it.device,
                            it.seq,
                            it.timestampMillis,
                            it.typeTag,
                            it.payload,
                            it.chain,
                        )
                    },
                ).toInt()
        }

    suspend fun sealReport(conversationId: String): SealReport =
        withContext(Dispatchers.IO) {
            store.sealReport(conversationId)
        }

    suspend fun recordSeal(conversationId: String): Seal? =
        withContext(Dispatchers.IO) { store.recordSeal(conversationId) }

    suspend fun sealConversation(
        conversationId: String,
        secretKey: ByteArray,
    ): Seal? = withContext(Dispatchers.IO) { store.sealConversation(conversationId, secretKey) }

    suspend fun setTitle(
        conversationId: String,
        title: String,
    ) {
        withContext(Dispatchers.IO) { store.setTitle(conversationId, title) }
        noteLocalWrite()
    }

    suspend fun delete(conversationId: String) =
        withContext(Dispatchers.IO) { store.deleteConversation(conversationId) }

    suspend fun pruneBefore(cutoffMillis: Long): List<String> =
        withContext(Dispatchers.IO) { store.pruneConversationsBefore(cutoffMillis) }

    suspend fun conversation(id: String): Conversation? =
        withContext(Dispatchers.IO) {
            store.conversation(id)?.conversation()
        }

    suspend fun all(): List<Conversation> = withContext(Dispatchers.IO) { loadConversations() }

    fun conversations(): Flow<List<Conversation>> = record.observe({ it.listTouched }) { loadConversations() }

    suspend fun usage(serverId: String): ServerUsage =
        withContext(Dispatchers.IO) {
            store
                .serverUsage(
                    serverId,
                ).let { ServerUsage(conversations = it.conversations.toInt(), armed = it.armed.toInt()) }
        }

    private fun loadConversations(): List<Conversation> = store.conversations().map { it.conversation() }

    suspend fun appendFromAgent(
        conversationId: String,
        events: List<SessionEvent>,
        cursor: Long?,
    ) {
        val delivered = withFollowUps(conversationId, events)
        if (delivered.isEmpty() && cursor == null) return
        withContext(Dispatchers.IO) { store.appendFromAgent(conversationId, delivered.map { it.newEvent() }, cursor) }
        noteLocalWrite()
    }

    suspend fun withFollowUps(
        conversationId: String,
        incoming: List<SessionEvent>,
    ): List<SessionEvent> {
        val starts = incoming.any { it is SessionEvent.Dequeued && it.payload.outcome == QueueOutcome.SENT }
        if (!starts) return incoming
        val lines =
            deliverFollowUps(
                withContext(Dispatchers.IO) { store.queuePayloads(conversationId) },
                incoming.map { WhelkJson.encodeToString(SessionEvent.serializer(), it) },
            )
        val events =
            lines.mapNotNull {
                runCatching { WhelkJson.decodeFromString(SessionEvent.serializer(), it) }.getOrNull()
            }
        return if (events.size == lines.size) events else incoming
    }

    suspend fun conversationsWithQueuedPrompts(): List<String> =
        withContext(Dispatchers.IO) { store.conversationsWithQueuedPrompts() }

    suspend fun append(
        conversationId: String,
        events: List<SessionEvent>,
    ) {
        if (events.isEmpty()) return
        withContext(Dispatchers.IO) { store.append(conversationId, events.map { it.newEvent() }) }
        noteLocalWrite()
    }

    suspend fun append(
        conversationId: String,
        events: List<SessionEvent>,
        binding: AgentBinding,
    ) {
        withContext(Dispatchers.IO) {
            store.appendUpdating(
                conversationId,
                events.map {
                    it.newEvent()
                },
                ConversationUpdate(binding = binding, piCursor = null),
            )
        }
        noteLocalWrite()
    }

    suspend fun timedEvents(conversationId: String): List<Pair<Long, SessionEvent>> =
        withContext(Dispatchers.IO) { store.events(conversationId, null).map { it.timestamp to it.decoded() } }

    suspend fun importEvents(
        conversationId: String,
        events: List<Pair<Long, SessionEvent>>,
    ) {
        if (events.isEmpty()) return
        withContext(Dispatchers.IO) {
            store.importEvents(
                conversationId,
                events.map { (at, event) ->
                    TimedNewEvent(at, event.typeTag, WhelkJson.encodeToString(SessionEvent.serializer(), event))
                },
            )
        }
    }

    suspend fun repairInterruptedConversations(
        cutOffMessage: String,
        noReplyMessage: String,
        limitedTo: List<String>? = null,
    ): List<String> = withContext(Dispatchers.IO) { store.repairInterrupted(cutOffMessage, noReplyMessage, limitedTo) }

    suspend fun saveDraft(
        conversationId: String,
        draft: String?,
    ) = withContext(Dispatchers.IO) { store.saveDraft(conversationId, draft) }

    suspend fun events(conversationId: String): List<TimedSessionEvent> =
        withContext(Dispatchers.IO) {
            store.events(conversationId, null).map { TimedSessionEvent(it.timestamp, it.decoded()) }
        }

    suspend fun search(query: String): SearchResults =
        withContext(Dispatchers.IO) {
            val found = store.search(query)
            SearchResults(
                hits =
                    found.hits.map {
                        SearchHit(
                            conversationId = it.conversationId,
                            conversationTitle = it.conversationTitle,
                            whenMs = it.whenMs,
                            role = it.role,
                            snippet = it.snippet,
                        )
                    },
                truncated = found.truncated,
            )
        }

    suspend fun exportMarkdown(
        conversationId: String,
        title: String,
    ): String =
        withContext(Dispatchers.IO) {
            store.exportMarkdown(conversationId, title, strings.speakers).ifEmpty {
                throw LogDecodeException("whelk-record refused the event log")
            }
        }

    suspend fun exportJson(
        conversationId: String,
        title: String,
    ): String =
        withContext(Dispatchers.IO) {
            store.exportJson(conversationId, title).ifEmpty {
                throw LogDecodeException("whelk-record refused the event log")
            }
        }

    suspend fun exportArchive(passphrase: String): ByteArray =
        withContext(Dispatchers.IO) {
            store.exportArchive(passphrase)
        }

    suspend fun importArchive(
        sealed: ByteArray,
        passphrase: String,
        cutOffMessage: String,
        noReplyMessage: String,
    ): ArchiveImportSummary =
        withContext(Dispatchers.IO) {
            store.importArchive(sealed, passphrase, cutOffMessage, noReplyMessage)
        }

    suspend fun artifacts(): List<ArtifactEntry> =
        withContext(Dispatchers.IO) { store.artifacts(strings.untitledArtifact) }

    suspend fun documents(conversationId: String? = null): List<DocumentArtifact> =
        withContext(Dispatchers.IO) { store.documents(conversationId) }

    suspend fun board(projectId: String): List<BoardCard> = withContext(Dispatchers.IO) { store.board(projectId) }

    suspend fun boardNote(conversationId: String): String? =
        withContext(Dispatchers.IO) { store.boardNote(conversationId) }

    fun waiting(): Flow<WaitingList> = record.observe({ it.listTouched }) { store.waitingForYou() }

    suspend fun usageMetrics(): List<ModelMetrics>? = withContext(Dispatchers.IO) { store.usageMetrics() }

    private val liveTranscripts =
        object : LinkedHashMap<String, LiveTranscript>(LIVE_TRANSCRIPTS, 0.75f, true) {
            override fun removeEldestEntry(eldest: MutableMap.MutableEntry<String, LiveTranscript>): Boolean =
                size > LIVE_TRANSCRIPTS
        }

    fun liveTranscript(conversationId: String): LiveTranscript =
        synchronized(liveTranscripts) {
            liveTranscripts.getOrPut(conversationId) { LiveTranscript(conversationId) }
        }

    inner class LiveTranscript internal constructor(
        private val conversationId: String,
    ) {
        private val resumable = ResumableTranscript()
        private val lock = Mutex()

        val states: Flow<TranscriptState> =
            record.observe({ it.touches("event", conversationId) }) { readable() }

        suspend fun now(): TranscriptState =
            withContext(Dispatchers.IO) {
                lock.withLock {
                    SpeedTrace.section(SpeedTrace.FOLD_FLUSH) {
                        resumable.state(
                            total = store.eventCount(conversationId).toInt(),
                            after = { cursor -> store.events(conversationId, cursor).map { it.cursored() } },
                        )
                    }
                }
            }

        suspend fun readable(): TranscriptState =
            try {
                now()
            } catch (failure: LogDecodeException) {
                TranscriptState(
                    turnError =
                        SessionError(
                            code = ErrorCode.DECODE,
                            message = strings.logUnreadable,
                            underlying = failure.detail,
                        ),
                )
            }
    }

    internal companion object {
        const val LIVE_TRANSCRIPTS = 4
    }
}

private fun SessionEvent.newEvent(): NewEvent =
    NewEvent(typeTag, WhelkJson.encodeToString(SessionEvent.serializer(), this))

private fun StoredRow.decoded(): SessionEvent =
    runCatching { WhelkJson.decodeFromString(SessionEvent.serializer(), payload) }
        .getOrElse { throw LogDecodeException("stored event failed to decode: ${it.message}") }

private fun StoredRow.raw(): RawEventRow = RawEventRow(seq, timestamp, typeTag, payload, chain, device)

private fun StoredRow.cursored(): CursoredEvent =
    CursoredEvent(cursor = EventCursor(seq, device), timed = TimedEvent(timestampMs = timestamp, eventJson = payload))

private fun Conversation.row(): ConversationRow =
    ConversationRow(
        id = id,
        title = title,
        createdAt = createdAt,
        updatedAt = updatedAt,
        pinned = pinned,
        serverId = serverId,
        modelId = modelId,
        systemPrompt = systemPrompt,
        projectId = projectId,
        agentSessionId = agentSessionId.present(),
        agentHarness = agentHarness.present(),
        agentHost = agentHost.present(),
        agentWorkspace = agentWorkspace.present(),
        agentCursor = agentCursor,
        draft = draft,
        presetConnectorIds = WhelkJson.encodeToString(ListSerializer(String.serializer()), presetConnectorIds),
        piCursor = null,
        reasoningEffort = reasoningEffort,
    )

private fun ConversationRow.conversation(): Conversation =
    Conversation(
        id = id,
        title = title,
        createdAt = createdAt,
        updatedAt = updatedAt,
        pinned = pinned,
        serverId = serverId,
        modelId = modelId,
        systemPrompt = systemPrompt,
        reasoningEffort = reasoningEffort,
        projectId = projectId,
        presetConnectorIds = decodeConnectorIds(presetConnectorIds),
        agentSessionId = agentSessionId.present(),
        agentHarness = agentHarness.present(),
        agentHost = agentHost.present(),
        agentWorkspace = agentWorkspace.present(),
        agentCursor = agentCursor,
        draft = draft,
    )

private fun decodeConnectorIds(raw: String): List<String> {
    if (raw.isBlank()) return emptyList()
    return runCatching {
        WhelkJson.decodeFromString(ListSerializer(String.serializer()), raw)
    }.getOrDefault(emptyList())
}

private fun String?.present(): String? = this?.takeIf { it.isNotBlank() }

data class RemoteEvent(
    val conversationId: String,
    val device: String,
    val seq: Long,
    val timestampMillis: Long,
    val typeTag: String,
    val payload: String,
    val chain: String,
)

data class RawEventRow(
    val seq: Long,
    val timestampMillis: Long,
    val typeTag: String,
    val payload: String,
    val chain: String,
    val device: String,
)

data class SearchHit(
    val conversationId: String,
    val conversationTitle: String,
    val whenMs: Long?,
    val role: String,
    val snippet: String,
)

data class SearchResults(
    val hits: List<SearchHit> = emptyList(),
    val truncated: Boolean = false,
)
