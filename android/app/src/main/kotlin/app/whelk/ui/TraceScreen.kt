package app.whelk.ui

import android.content.Context
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import app.whelk.R
import app.whelk.core.storage.SecretStore
import app.whelk.models.RunTrace
import app.whelk.models.TraceClient
import app.whelk.models.TraceToolCall
import app.whelk.models.TraceTurn
import app.whelk.models.TransportFailure
import app.whelk.ui.components.HairlineDivider
import app.whelk.ui.components.LedgerLabel
import app.whelk.ui.components.TextLink
import app.whelk.ui.theme.WhelkSpacing
import app.whelk.ui.theme.WhelkTheme
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

private fun traceFailure(
    context: Context,
    problem: Throwable,
): String =
    (problem as? TransportFailure)?.error?.userMessage(context)
        ?: context.getString(R.string.trace_unreachable)

@Composable
private fun ScreenScaffold(
    title: String,
    onBack: () -> Unit,
    modifier: Modifier = Modifier,
    content: @Composable () -> Unit,
) {
    Column(
        modifier
            .fillMaxSize()
            .background(WhelkTheme.colors.background)
            .windowInsetsPadding(WindowInsets.safeDrawing),
    ) {
        Row(
            Modifier.fillMaxWidth().padding(WhelkSpacing.large),
            horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.medium),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            TextLink(text = stringResource(R.string.back), onClick = onBack)
            Text(text = title, style = WhelkTheme.type.ui(17), color = WhelkTheme.colors.foreground)
        }
        HairlineDivider()
        Column(
            Modifier
                .fillMaxSize()
                .verticalScroll(rememberScrollState())
                .padding(WhelkSpacing.large),
            verticalArrangement = Arrangement.spacedBy(WhelkSpacing.medium),
        ) {
            content()
        }
    }
}

@Composable
private fun Note(
    text: String,
    color: androidx.compose.ui.graphics.Color = WhelkTheme.colors.secondary,
    modifier: Modifier = Modifier,
) {
    Text(text = text, style = WhelkTheme.type.ui(15), color = color, modifier = modifier)
}

@Composable
private fun DataLine(
    text: String,
    color: androidx.compose.ui.graphics.Color = WhelkTheme.colors.secondary,
) {
    Text(text = text, style = WhelkTheme.type.data(12), color = color)
}

@Composable
fun TraceScreen(
    baseUrl: String,
    serverId: String,
    sessionId: String,
    secrets: SecretStore,
    onBack: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val context = LocalContext.current
    var loaded by remember { mutableStateOf(false) }
    var trace by remember { mutableStateOf<RunTrace?>(null) }
    var failure by remember { mutableStateOf<String?>(null) }

    LaunchedEffect(baseUrl, serverId, sessionId) {
        failure = null
        withContext(Dispatchers.IO) {
            runCatching { TraceClient(baseUrl, secrets.apiKey(serverId)).trace(sessionId) }
        }.onSuccess { trace = it }
            .onFailure { failure = traceFailure(context, it) }
        loaded = true
    }

    ScreenScaffold(title = stringResource(R.string.trace_title), onBack = onBack, modifier = modifier) {
        val turns = trace?.turns.orEmpty()
        when {
            !loaded -> Note(stringResource(R.string.trace_loading))
            failure != null ->
                Note(failure!!, color = WhelkTheme.colors.failure, modifier = Modifier.testTag("trace-error"))
            turns.isEmpty() ->
                Note(
                    stringResource(R.string.trace_empty),
                    color = WhelkTheme.colors.foreground,
                    modifier = Modifier.testTag("trace-empty"),
                )
            else -> {
                Note(stringResource(R.string.trace_footer))
                turns.forEachIndexed { index, turn ->
                    TurnBlock(index = index + 1, turn = turn)
                    HairlineDivider()
                }
            }
        }
    }
}

@Composable
private fun TurnBlock(
    index: Int,
    turn: TraceTurn,
) {
    Column(
        Modifier
            .fillMaxWidth()
            .testTag("trace-turn-${turn.messageId}"),
        verticalArrangement = Arrangement.spacedBy(WhelkSpacing.tight),
    ) {
        LedgerLabel(stringResource(R.string.trace_turn, index))
        turn.model?.let { DataLine(it, color = WhelkTheme.colors.foreground) }
        turn.server?.let { DataLine(it) }
        turn.stopReason?.let { Note(stringResource(R.string.trace_stop_reason, it)) }
        turn.tokens?.let { tokens ->
            DataLine(
                stringResource(
                    R.string.trace_tokens,
                    tokens.promptTokens,
                    tokens.completionTokens,
                    tokens.totalTokens,
                ),
            )
        }
        if (turn.toolCalls.isNotEmpty()) {
            LedgerLabel(stringResource(R.string.trace_tools))
            turn.toolCalls.forEach { call -> ToolCallRow(call) }
        }
        turn.errors.forEach { error ->
            Note(error, color = WhelkTheme.colors.failure)
        }
        if (turn.reverts.isNotEmpty()) {
            LedgerLabel(stringResource(R.string.trace_reverts))
            turn.reverts.forEach { revert -> Note(revert, color = WhelkTheme.colors.foreground) }
        }
    }
}

@Composable
private fun ToolCallRow(call: TraceToolCall) {
    Column(verticalArrangement = Arrangement.spacedBy(WhelkSpacing.tight)) {
        DataLine(call.name, color = WhelkTheme.colors.foreground)
        val meta =
            buildList {
                call.connector?.let { add(it) }
                call.rung?.let { add(it) }
                call.status?.let { add(it) }
                call.durationMs?.let { add(stringResource(R.string.trace_duration, it)) }
                if (call.approvalRequested) add(stringResource(R.string.trace_approval))
            }.joinToString("  ·  ")
        if (meta.isNotEmpty()) DataLine(meta)
    }
}
