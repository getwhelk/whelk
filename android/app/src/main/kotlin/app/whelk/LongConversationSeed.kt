package app.whelk

import android.content.Intent
import app.whelk.core.event.Channel
import app.whelk.core.event.MessageDelta
import app.whelk.core.event.MessageEnd
import app.whelk.core.event.MessageStart
import app.whelk.core.event.Role
import app.whelk.core.event.SessionEvent
import app.whelk.core.event.StopReason
import app.whelk.core.storage.Conversation
import app.whelk.core.storage.ServerConfig
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.runBlocking

object LongConversationSeed {
    const val EXTRA_MESSAGES = "whelk-seed-long-conversation"
    const val EXTRA_SERVER = "whelk-seed-server"
    const val EXTRA_MODEL = "whelk-seed-model"
    const val CONVERSATION_ID = "seed-long-conversation"
    const val SERVER_ID = "seed-server"
    const val TITLE = "Long conversation"

    private val paragraph = "The record keeps every word of this reply. ".repeat(12)

    fun seedIfAsked(
        container: AppContainer,
        intent: Intent?,
    ) {
        if (!BuildConfig.ALLOW_SEED || intent == null) return
        val messages = intent.getIntExtra(EXTRA_MESSAGES, 0)
        if (messages <= 0) return
        runBlocking(Dispatchers.IO) {
            if (container.conversations.conversation(CONVERSATION_ID) != null) return@runBlocking
            val model = intent.getStringExtra(EXTRA_MODEL)
            val server =
                intent.getStringExtra(EXTRA_SERVER)?.let { url ->
                    ServerConfig(id = SERVER_ID, name = "Mock", baseUrl = url, defaultModel = model)
                        .also { container.servers.save(it) }
                }
            container.conversations.create(
                Conversation(id = CONVERSATION_ID, title = TITLE, serverId = server?.id, modelId = model),
            )
            val at = System.currentTimeMillis()
            container.conversations.importEvents(CONVERSATION_ID, events(messages).map { at to it })
        }
    }

    internal fun events(messages: Int): List<SessionEvent> =
        (0 until messages).flatMap { index ->
            val id = "m$index"
            val role = if (index % 2 == 0) Role.USER else Role.ASSISTANT
            listOfNotNull(
                SessionEvent.Start(MessageStart(messageId = id, role = role)),
                SessionEvent.Delta(MessageDelta(messageId = id, channel = Channel.TEXT, text = paragraph)),
                SessionEvent.End(MessageEnd(messageId = id, stopReason = StopReason.NATURAL)),
                SessionEvent.Done.takeIf { role == Role.ASSISTANT },
            )
        }
}
