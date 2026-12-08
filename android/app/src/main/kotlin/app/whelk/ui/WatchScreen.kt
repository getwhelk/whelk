package app.whelk.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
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
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import app.whelk.R
import app.whelk.agent.WatchEnd
import app.whelk.agent.WatchSession
import app.whelk.agent.WatchTarget
import app.whelk.core.adapter.WhelkHubAdapter
import app.whelk.ui.chat.ErrorNotice
import app.whelk.ui.chat.MessageView
import app.whelk.ui.chat.PermissionCard
import app.whelk.ui.components.HairlineDivider
import app.whelk.ui.components.TextLink
import app.whelk.ui.theme.WhelkSpacing
import app.whelk.ui.theme.WhelkTheme
import kotlinx.coroutines.flow.Flow
import uniffi.whelk_core.WatchLink

private sealed interface WatchPhase {
    data object Opening : WatchPhase

    data object NotFound : WatchPhase

    data class Watching(
        val target: WatchTarget,
        val session: WatchSession,
    ) : WatchPhase
}

@Composable
fun WatchScreen(
    link: WatchLink,
    find: suspend (WatchLink) -> WatchTarget?,
    events: (WatchTarget) -> (Long) -> Flow<WhelkHubAdapter.Received>,
    onBack: () -> Unit,
    modifier: Modifier = Modifier,
) {
    var phase by remember(link) { mutableStateOf<WatchPhase>(WatchPhase.Opening) }
    LaunchedEffect(link) {
        val target = find(link)
        if (target == null) {
            phase = WatchPhase.NotFound
            return@LaunchedEffect
        }
        val session = WatchSession(events(target))
        phase = WatchPhase.Watching(target, session)
        session.follow()
    }

    val fallbackTitle = stringResource(R.string.watch_title_fallback)
    val title =
        when (val shown = phase) {
            is WatchPhase.Watching -> link.title ?: workspaceName(shown.target.summary.workspace) ?: fallbackTitle
            else -> link.title ?: fallbackTitle
        }

    Column(
        modifier
            .fillMaxSize()
            .background(WhelkTheme.colors.background)
            .windowInsetsPadding(WindowInsets.safeDrawing)
            .testTag("watch-screen"),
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
        if (phase !is WatchPhase.NotFound) {
            Text(
                text = stringResource(R.string.watch_read_only),
                style = WhelkTheme.type.ui(15),
                color = WhelkTheme.colors.foreground,
                modifier =
                    Modifier
                        .fillMaxWidth()
                        .padding(horizontal = WhelkSpacing.large, vertical = WhelkSpacing.medium)
                        .testTag("watch-read-only"),
            )
            HairlineDivider()
        }
        when (val shown = phase) {
            WatchPhase.Opening -> Sentence(stringResource(R.string.watch_opening))
            WatchPhase.NotFound ->
                Sentence(stringResource(R.string.watch_not_found), Modifier.testTag("watch-not-found"))
            is WatchPhase.Watching -> WatchTranscript(shown.session)
        }
    }
}

@Composable
private fun Sentence(
    text: String,
    modifier: Modifier = Modifier,
) {
    Text(
        text = text,
        style = WhelkTheme.type.ui(15),
        color = WhelkTheme.colors.foreground,
        modifier = modifier.fillMaxWidth().padding(WhelkSpacing.large),
    )
}

@Composable
private fun WatchTranscript(session: WatchSession) {
    val transcript by session.transcript.collectAsStateWithLifecycle()
    val end by session.end.collectAsStateWithLifecycle()
    val wait by session.waiting.collectAsStateWithLifecycle()
    val context = LocalContext.current
    val endSentence =
        when (val ended = end) {
            WatchEnd.Unshared -> stringResource(R.string.watch_unshared)
            is WatchEnd.Refused -> remember(ended) { ended.error.userMessage(context) }
            null -> null
        }

    wait?.let {
        Text(
            text = stringResource(R.string.chat_tail_wait, it.seconds, it.attempt),
            style = WhelkTheme.type.ui(13),
            color = WhelkTheme.colors.foreground,
            modifier = Modifier.padding(horizontal = WhelkSpacing.large, vertical = WhelkSpacing.tight),
        )
        HairlineDivider()
    }
    Box(Modifier.fillMaxSize(), contentAlignment = Alignment.TopCenter) {
        LazyColumn(
            modifier =
                Modifier
                    .fillMaxSize()
                    .widthIn(max = WhelkSpacing.readingMeasure + WhelkSpacing.large * 2),
            verticalArrangement = Arrangement.spacedBy(WhelkSpacing.medium),
            contentPadding = PaddingValues(horizontal = WhelkSpacing.large, vertical = WhelkSpacing.medium),
        ) {
            if (transcript.messages.isEmpty() && endSentence == null) {
                item(key = "watch-empty") { Sentence(stringResource(R.string.watch_empty)) }
            }
            items(transcript.messages, key = { it.id }) { message ->
                MessageView(
                    message,
                    awaitingPermissionCallId = transcript.pendingPermission?.toolCallId,
                    askedByOwner = true,
                )
            }
            transcript.pendingPermission?.let { request ->
                item(key = "watch-permission") {
                    PermissionCard(request = request, onDecide = {}, readOnly = true)
                }
            }
            transcript.turnError?.let { error ->
                item(key = "watch-turn-error") { ErrorNotice(error) }
            }
            endSentence?.let { sentence ->
                item(key = "watch-end") {
                    Text(
                        text = sentence,
                        style = WhelkTheme.type.ui(15),
                        color = WhelkTheme.colors.foreground,
                        modifier = Modifier.fillMaxWidth().testTag("watch-end"),
                    )
                }
            }
        }
    }
}

internal fun workspaceName(workspace: String): String? =
    workspace
        .trim()
        .trimEnd('/')
        .substringAfterLast('/')
        .ifBlank { null }
