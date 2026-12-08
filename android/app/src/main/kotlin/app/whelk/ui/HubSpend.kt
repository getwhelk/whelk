package app.whelk.ui

import android.content.Context
import app.whelk.AppContainer
import app.whelk.core.adapter.WhelkHubAdapter
import app.whelk.core.storage.ServerKind
import app.whelk.hubBearer
import kotlinx.coroutines.async
import kotlinx.coroutines.awaitAll
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.flow.first
import uniffi.whelk_core.SessionMode
import uniffi.whelk_core.hubSpendRow

data class HubSpend(
    val id: String,
    val title: String,
    val spent: String,
    val loop: Loop?,
) {
    data class Loop(
        val cap: String,
        val used: String,
    )
}

suspend fun hubSpend(
    context: Context,
    container: AppContainer,
): List<HubSpend> =
    coroutineScope {
        val servers = container.servers.all()
        val harness = ServerKind.WHELK_DAEMON.wire
        val armed =
            container.conversations
                .conversations()
                .first()
                .filter { it.agentHarness == harness && it.mode == SessionMode.WORK }
        armed
            .map { record ->
                async { spendFor(context, container, servers, record) }
            }.awaitAll()
            .filterNotNull()
            .sortedWith(
                compareBy(String.CASE_INSENSITIVE_ORDER, HubSpend::title).thenBy(HubSpend::id),
            )
    }

private suspend fun spendFor(
    context: Context,
    container: AppContainer,
    servers: List<app.whelk.core.storage.ServerConfig>,
    record: app.whelk.core.storage.Conversation,
): HubSpend? {
    val host = record.agentHost
    val sessionId = record.agentSessionId
    if (host.isNullOrEmpty() || sessionId == null) return null
    val server =
        servers.firstOrNull { it.baseUrl == host && it.kind.isAgentBackend } ?: return null
    val adapter =
        WhelkHubAdapter(
            context,
            host,
            hubBearer(server.id, container.secrets, container.settings),
            container.secrets.apiKey(server.id),
        )
    val status = runCatching { adapter.loopStatus(sessionId) }.getOrNull() ?: return null
    val row =
        hubSpendRow(
            status.spentMicros?.toULong(),
            status.active,
            status.spendCapMicros?.toULong(),
            status.loopSpentMicros?.toULong(),
        ) ?: return null
    val cap = row.loopCap
    val used = row.loopUsed
    return HubSpend(
        id = record.id,
        title = record.title,
        spent = row.spent,
        loop = if (cap != null && used != null) HubSpend.Loop(cap, used) else null,
    )
}
