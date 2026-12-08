package app.whelk.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import app.whelk.R
import app.whelk.core.adapter.WhelkHubAdapter
import app.whelk.ui.components.HairlineDivider
import app.whelk.ui.components.LedgerLabel
import app.whelk.ui.components.TextLink
import app.whelk.ui.components.Tuck
import app.whelk.ui.theme.WhelkSpacing
import app.whelk.ui.theme.WhelkTheme

sealed interface HubSessionsPhase {
    data object Loading : HubSessionsPhase

    data class Ready(
        val groups: List<WhelkHubAdapter.SessionGroup>,
    ) : HubSessionsPhase

    data object NoServer : HubSessionsPhase

    data object Unreachable : HubSessionsPhase
}

@Composable
fun HubSessionsScreen(
    phase: HubSessionsPhase,
    onAttach: (WhelkHubAdapter.SessionSummary) -> Unit,
    onOpenTrace: (WhelkHubAdapter.SessionSummary) -> Unit,
    onRetry: () -> Unit,
    onBack: () -> Unit,
    modifier: Modifier = Modifier,
    onShare: (WhelkHubAdapter.SessionSummary) -> Unit = {},
    onUnshare: (WhelkHubAdapter.SessionSummary) -> Unit = {},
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
            Text(
                text = stringResource(R.string.sessions_title),
                style = WhelkTheme.type.ui(17),
                color = WhelkTheme.colors.foreground,
            )
        }
        HairlineDivider()

        when (phase) {
            HubSessionsPhase.Loading -> Note(stringResource(R.string.sessions_loading))
            HubSessionsPhase.NoServer -> Note(stringResource(R.string.sessions_no_server))
            HubSessionsPhase.Unreachable -> {
                Note(stringResource(R.string.sessions_unreachable))
                Text(
                    text = stringResource(R.string.sessions_retry),
                    style = WhelkTheme.type.ui(15),
                    color = WhelkTheme.colors.accent,
                    modifier =
                        Modifier
                            .padding(horizontal = WhelkSpacing.large)
                            .clickable(onClick = onRetry, role = Role.Button),
                )
            }
            is HubSessionsPhase.Ready ->
                if (phase.groups.isEmpty()) {
                    Tuck(
                        width = 120.dp,
                        modifier =
                            Modifier
                                .align(Alignment.CenterHorizontally)
                                .padding(top = WhelkSpacing.large),
                    )
                    Note(stringResource(R.string.sessions_empty))
                } else {
                    LazyColumn(Modifier.fillMaxSize()) {
                        phase.groups.forEach { group ->
                            item(key = group.session.sessionId) {
                                HubSessionRow(
                                    summary = group.session,
                                    isChild = false,
                                    onAttach = onAttach,
                                    onOpenTrace = onOpenTrace,
                                    sharing = SharingActions(onShare, onUnshare),
                                )
                                HairlineDivider()
                            }
                            items(group.children, key = { it.sessionId }) { child ->
                                HubSessionRow(
                                    summary = child,
                                    isChild = true,
                                    onAttach = onAttach,
                                    onOpenTrace = onOpenTrace,
                                )
                                HairlineDivider()
                            }
                        }
                    }
                }
        }
    }
}

@Composable
private fun Note(text: String) {
    Text(
        text = text,
        style = WhelkTheme.type.ui(15),
        color = WhelkTheme.colors.secondary,
        modifier = Modifier.fillMaxWidth().padding(WhelkSpacing.large),
    )
}

@Composable
private fun HubSessionRow(
    summary: WhelkHubAdapter.SessionSummary,
    isChild: Boolean,
    onAttach: (WhelkHubAdapter.SessionSummary) -> Unit,
    onOpenTrace: (WhelkHubAdapter.SessionSummary) -> Unit,
    sharing: SharingActions? = null,
) {
    val noModel = stringResource(R.string.sessions_no_model)
    val turns = stringResource(R.string.sessions_turns, summary.turns)
    val status =
        when (summary.status) {
            "waiting_for_you" -> stringResource(R.string.sessions_waiting)
            "working" -> stringResource(R.string.sessions_working)
            "done" -> stringResource(R.string.sessions_done)
            else -> stringResource(R.string.sessions_idle)
        }
    val meta =
        buildList {
            add(status)
            add(summary.model.ifBlank { noModel })
            add(turns)
        }.joinToString("  ·  ")
    val subagent = stringResource(R.string.sessions_subagent)

    Column(
        Modifier
            .fillMaxWidth()
            .clickable(role = Role.Button) { onAttach(summary) }
            .padding(
                start = if (isChild) WhelkSpacing.large * 2 else WhelkSpacing.large,
                top = WhelkSpacing.large,
                end = WhelkSpacing.large,
                bottom = WhelkSpacing.large,
            ),
    ) {
        val name =
            summary.workspace
                .trim()
                .trimEnd('/')
                .substringAfterLast('/')
        Text(
            text =
                if (isChild) {
                    "$subagent  ·  ${name.ifBlank {
                        summary.sessionId
                    }}"
                } else {
                    name.ifBlank { summary.sessionId }
                },
            style = WhelkTheme.type.ui(15),
            color = WhelkTheme.colors.foreground,
        )
        Text(
            text = meta,
            style = WhelkTheme.type.ui(12),
            color = WhelkTheme.colors.secondary,
        )
        if (sharing != null && summary.shared) {
            LedgerLabel(
                stringResource(R.string.sessions_shared),
                Modifier.padding(top = WhelkSpacing.tight).testTag("session-shared-${summary.sessionId}"),
            )
        }
        FlowRow(
            Modifier.padding(top = WhelkSpacing.tight),
            horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.large),
            verticalArrangement = Arrangement.spacedBy(WhelkSpacing.tight),
        ) {
            TextLink(
                text = stringResource(R.string.trace_open),
                onClick = { onOpenTrace(summary) },
            )
            if (sharing != null) {
                TextLink(
                    text = stringResource(R.string.sessions_share),
                    onClick = { sharing.share(summary) },
                    modifier = Modifier.testTag("session-share-${summary.sessionId}"),
                )
                if (summary.shared) {
                    TextLink(
                        text = stringResource(R.string.sessions_unshare),
                        onClick = { sharing.unshare(summary) },
                        modifier = Modifier.testTag("session-unshare-${summary.sessionId}"),
                    )
                }
            }
        }
    }
}

private class SharingActions(
    val share: (WhelkHubAdapter.SessionSummary) -> Unit,
    val unshare: (WhelkHubAdapter.SessionSummary) -> Unit,
)
