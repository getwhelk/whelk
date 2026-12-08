package app.whelk.agent

import android.content.Context
import app.whelk.core.adapter.WhelkHubAdapter
import app.whelk.core.event.SessionEvent
import app.whelk.core.storage.ConversationStore
import app.whelk.core.storage.SecretStore
import app.whelk.core.storage.ServerStore
import app.whelk.hubBearer
import app.whelk.push.ParkedQuestions
import app.whelk.settings.WhelkSettings
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import uniffi.whelk_core.SessionMode

class ArmedSessionTails(
    private val appContext: Context,
    private val conversations: ConversationStore,
    private val servers: ServerStore,
    private val secrets: SecretStore,
    private val settings: WhelkSettings,
    private val scope: CoroutineScope,
) {
    private val tails = mutableMapOf<String, Job>()

    private val waits = MutableStateFlow<Map<String, TailWait>>(emptyMap())
    val tailWaits: StateFlow<Map<String, TailWait>> = waits.asStateFlow()

    private val detached = mutableSetOf<String>()
    private val lock = Mutex()

    fun attachAll() {
        scope.launch {
            conversations
                .conversations()
                .first()
                .filter { it.mode == SessionMode.WORK && it.agentHarness in TAILED_HARNESSES }
                .forEach { attach(it.id) }
        }
    }

    fun attach(conversationId: String) {
        scope.launch {
            lock.withLock {
                if (tails[conversationId]?.isActive == true) return@withLock
                if (conversationId in detached) return@withLock
                val conversation = conversations.conversation(conversationId) ?: return@withLock
                val sessionId = conversation.agentSessionId ?: return@withLock
                if (conversation.agentHarness !in TAILED_HARNESSES) return@withLock
                val host = conversation.agentHost ?: return@withLock
                val server =
                    servers.all().firstOrNull { it.baseUrl == host && it.kind.isAgentBackend }
                        ?: return@withLock
                val adapter =
                    WhelkHubAdapter(
                        context = appContext,
                        baseUrl = host,
                        bearerToken = hubBearer(server.id, secrets, settings),
                        member = secrets.apiKey(server.id),
                    )
                tails[conversationId] =
                    scope.launch {
                        read(adapter, conversationId, sessionId, conversation.agentCursor)
                    }
            }
        }
    }

    suspend fun isReading(conversationId: String): Boolean = lock.withLock { tails[conversationId]?.isActive == true }

    suspend fun detach(conversationId: String) {
        val job =
            lock.withLock {
                detached += conversationId
                tails.remove(conversationId)
            }
        job?.cancelAndJoin()
    }

    suspend fun release(conversationId: String) {
        lock.withLock { detached -= conversationId }
    }

    private suspend fun read(
        adapter: WhelkHubAdapter,
        conversationId: String,
        sessionId: String,
        since: Long?,
    ) {
        try {
            follower(adapter, conversationId, sessionId).follow(since ?: REPLAY_FROM_START)
        } finally {
            showWait(conversationId, null)
        }
    }

    private fun follower(
        adapter: WhelkHubAdapter,
        conversationId: String,
        sessionId: String,
    ) = SessionFollower(
        events = { cursor -> adapter.events(sessionId, sinceSeq = cursor) },
        write = { events, cursor ->
            conversations.appendFromAgent(conversationId, events, cursor)
            runCatching { ParkedQuestions.reflect(appContext, conversationId) }
        },
        record = { event -> conversations.append(conversationId, listOf(event)) },
        ended = { error ->
            conversations.append(
                conversationId,
                listOf(SessionEvent.Failure(error.sessionError(appContext, null))),
            )
        },
        waiting = { wait -> showWait(conversationId, wait) },
    )

    private fun showWait(
        conversationId: String,
        wait: TailWait?,
    ) {
        waits.update { current -> if (wait == null) current - conversationId else current + (conversationId to wait) }
    }

    private companion object {
        val TAILED_HARNESSES = setOf("whelk_daemon", "opencode", "acp_dsh")

        const val REPLAY_FROM_START = -1L
    }
}
