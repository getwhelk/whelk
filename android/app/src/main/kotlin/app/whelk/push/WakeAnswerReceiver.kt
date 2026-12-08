package app.whelk.push

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import app.whelk.core.adapter.WhelkHubAdapter
import app.whelk.hubBearer
import app.whelk.whelk
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.launch

// / Answers a parked permission from the notification's button, without
// / opening the app: the same call the chat's card makes. A refusal from the
// / server re-posts the notification, so an answer that did not land is not
// / mistaken for one that did.
class WakeAnswerReceiver : BroadcastReceiver() {
    override fun onReceive(
        context: Context,
        intent: Intent,
    ) {
        if (intent.action != ACTION) return
        val conversationId = intent.getStringExtra(EXTRA_CONVERSATION) ?: return
        val sessionId = intent.getStringExtra(EXTRA_SESSION) ?: return
        val requestId = intent.getStringExtra(EXTRA_REQUEST) ?: return
        val optionId = intent.getStringExtra(EXTRA_OPTION) ?: return
        val pending = goAsync()
        val container = context.whelk
        scope.launch {
            try {
                WakeNotification.cancelParked(context, conversationId)
                val conversation = container.conversations.all().firstOrNull { it.id == conversationId }
                val host = conversation?.agentHost
                val server = container.servers.all().firstOrNull { it.baseUrl == host }
                if (host == null || server == null) return@launch
                val adapter =
                    WhelkHubAdapter(
                        context.applicationContext,
                        server.baseUrl,
                        hubBearer(server.id, container.secrets, container.settings),
                        container.secrets.apiKey(server.id),
                    )
                runCatching { adapter.answerPermission(sessionId, requestId, optionId) }
                    .onFailure { ParkedQuestions.repost(context, conversationId) }
            } finally {
                pending.finish()
            }
        }
    }

    companion object {
        const val ACTION = "app.whelk.ANSWER_PERMISSION"
        const val EXTRA_CONVERSATION = "conversation"
        const val EXTRA_SESSION = "session"
        const val EXTRA_REQUEST = "request"
        const val EXTRA_OPTION = "option"
        private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    }
}
