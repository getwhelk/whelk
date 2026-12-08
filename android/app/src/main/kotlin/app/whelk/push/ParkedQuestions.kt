package app.whelk.push

import android.content.Context
import app.whelk.whelk

// / Which conversation's chat is on screen, so a question parked there is
// / drawn as the card and not as a notification; every other parked question
// / is a notification, the way Apple's `AlertPolicy` keys on visibility.
object ForegroundConversation {
    @Volatile
    var resumed: String? = null
}

object ParkedQuestions {
    // / After a tail flush: post a notification for the question the record
    // / now holds, or withdraw the one it no longer holds.
    suspend fun reflect(
        context: Context,
        conversationId: String,
    ) {
        val container = context.whelk
        val state = container.conversations.liveTranscript(conversationId).readable()
        val request = state.pendingPermission
        if (request == null) {
            WakeNotification.cancelParked(context, conversationId)
            return
        }
        if (ForegroundConversation.resumed == conversationId) return
        val conversation = container.conversations.all().firstOrNull { it.id == conversationId } ?: return
        val sessionId = conversation.agentSessionId ?: return
        val host = conversation.agentHost?.let { runCatching { java.net.URI(it).host }.getOrNull() }
        WakeNotification.showParked(
            context = context,
            conversationId = conversationId,
            sessionId = sessionId,
            title = conversation.title,
            host = host,
            request = request,
        )
    }

    suspend fun repost(
        context: Context,
        conversationId: String,
    ) = reflect(context, conversationId)
}
