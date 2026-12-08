package app.whelk.agent

import app.whelk.AppContainer
import app.whelk.core.adapter.AdapterError
import app.whelk.core.adapter.AdapterException
import app.whelk.core.adapter.WhelkHubAdapter
import app.whelk.core.event.ErrorCode
import app.whelk.core.event.ErrorReason
import app.whelk.core.event.SessionError
import app.whelk.core.event.SessionEvent
import app.whelk.core.storage.Conversation
import app.whelk.hubBearer

enum class PermissionAnswer { SENT, NO_SESSION, REFUSED }

suspend fun AppContainer.answerParkedPermission(
    conversation: Conversation,
    requestId: String,
    optionId: String,
): PermissionAnswer {
    val sessionId = conversation.agentSessionId ?: return PermissionAnswer.NO_SESSION
    val host = conversation.agentHost ?: return PermissionAnswer.NO_SESSION
    val server =
        servers.all().firstOrNull { it.baseUrl == host && it.kind.isAgentBackend }
            ?: return PermissionAnswer.NO_SESSION
    val adapter =
        WhelkHubAdapter(
            context = appContext,
            baseUrl = host,
            bearerToken = hubBearer(server.id, secrets, settings),
            member = secrets.apiKey(server.id),
        )
    val failure =
        runCatching { adapter.answerPermission(sessionId, requestId, optionId) }.exceptionOrNull()
            ?: return PermissionAnswer.SENT
    val error = (failure as? AdapterException)?.error
    val likelyApplied =
        error is AdapterError.Network ||
            error is AdapterError.ConnectivityTimeout ||
            error is AdapterError.ServerAnswerUnreadable
    if (likelyApplied) return PermissionAnswer.SENT
    conversations.append(
        conversation.id,
        listOf(
            SessionEvent.Failure(
                SessionError(
                    code = ErrorCode.NETWORK,
                    message = appContext.getString(app.whelk.core.R.string.agent_answer_failed),
                    underlying = failure.toString(),
                    messageKey = ErrorReason.AGENT_ANSWER_FAILED,
                ),
            ),
        ),
    )
    return PermissionAnswer.REFUSED
}
