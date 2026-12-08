package app.whelk.agent

import app.whelk.core.adapter.WhelkHubAdapter
import app.whelk.core.event.AgentBoundary
import app.whelk.core.event.ChildSessionView
import app.whelk.core.event.SessionEvent
import app.whelk.core.storage.Conversation
import app.whelk.core.storage.ConversationStore
import app.whelk.core.storage.ServerConfig
import kotlinx.coroutines.flow.first
import uniffi.whelk_record.AgentBinding

/**
 * Bind a fresh local conversation to a session the hub already holds, and return
 * its id. It mirrors arming, minus minting a session: the caller starts the tail.
 * A second attach to the same session on the same host reopens the conversation.
 */
suspend fun attachHubSession(
    conversations: ConversationStore,
    server: ServerConfig,
    summary: WhelkHubAdapter.SessionSummary,
): String =
    attachHubSession(
        conversations,
        HubSessionTarget(
            host = server.baseUrl,
            harness = server.kind.wire,
            sessionId = summary.sessionId,
            workspace = summary.workspace,
            model = summary.model,
            title = hubSessionTitle(summary),
        ),
    )

suspend fun attachChildSession(
    conversations: ConversationStore,
    parent: Conversation,
    child: ChildSessionView,
): String? {
    val host = parent.agentHost ?: return null
    val harness = parent.agentHarness ?: return null
    return attachHubSession(
        conversations,
        HubSessionTarget(
            host = host,
            harness = harness,
            sessionId = child.sessionId,
            workspace = parent.agentWorkspace.orEmpty(),
            model = parent.modelId.orEmpty(),
            title = childSessionTitle(child),
        ),
    )
}

data class HubSessionTarget(
    val host: String,
    val harness: String,
    val sessionId: String,
    val workspace: String,
    val model: String,
    val title: String,
)

private suspend fun attachHubSession(
    conversations: ConversationStore,
    target: HubSessionTarget,
): String {
    val existing =
        conversations
            .conversations()
            .first()
            .firstOrNull {
                it.agentSessionId == target.sessionId &&
                    it.agentHost == target.host &&
                    it.agentHarness == target.harness
            }
    if (existing != null) return existing.id

    val workspace = target.workspace.ifBlank { null }
    val created =
        conversations.create(
            Conversation(
                title = target.title,
                modelId = target.model.ifBlank { null },
            ),
        )
    conversations.append(
        created.id,
        listOf(
            SessionEvent.Boundary(
                AgentBoundary(
                    armed = true,
                    harness = target.harness,
                    host = target.host,
                    workspace = workspace,
                    sessionId = target.sessionId,
                    seededFromTranscript = false,
                ),
            ),
        ),
        AgentBinding(sessionId = target.sessionId, harness = target.harness, host = target.host, workspace = workspace),
    )
    return created.id
}

internal fun childSessionTitle(child: ChildSessionView): String {
    val line =
        child.prompt
            .lineSequence()
            .firstOrNull()
            .orEmpty()
            .trim()
    return line.take(80).ifBlank { child.sessionId }
}

internal fun hubSessionTitle(summary: WhelkHubAdapter.SessionSummary): String {
    val name =
        summary.workspace
            .trim()
            .trimEnd('/')
            .substringAfterLast('/')
    return name.ifBlank { summary.sessionId }
}
