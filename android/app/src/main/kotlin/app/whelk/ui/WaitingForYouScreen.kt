package app.whelk.ui

import androidx.annotation.StringRes
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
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
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import app.whelk.R
import app.whelk.core.event.PermissionOption
import app.whelk.core.event.PermissionRequest
import app.whelk.core.event.WhelkJson
import app.whelk.ui.chat.PermissionCard
import app.whelk.ui.components.HairlineDivider
import app.whelk.ui.components.TextLink
import app.whelk.ui.components.Tuck
import app.whelk.ui.theme.WhelkSpacing
import app.whelk.ui.theme.WhelkTheme
import uniffi.whelk_core.WaitLabel
import uniffi.whelk_core.WaitingItem
import uniffi.whelk_core.WaitingList

@Composable
fun WaitingForYouScreen(
    list: WaitingList,
    answering: Set<String>,
    failures: Map<String, String>,
    onAnswer: (WaitingItem, PermissionOption) -> Unit,
    onOpen: (String) -> Unit,
    onBack: () -> Unit,
    modifier: Modifier = Modifier,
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
                text = stringResource(R.string.conversation_status_waiting),
                style = WhelkTheme.type.ui(17),
                color = WhelkTheme.colors.foreground,
            )
        }
        HairlineDivider()
        if (list.unreadable.isNotEmpty()) {
            Text(
                text = pluralStringResource(R.plurals.waiting_unreadable, list.unreadable.size, list.unreadable.size),
                style = WhelkTheme.type.ui(14),
                color = WhelkTheme.colors.failure,
                modifier = Modifier.padding(WhelkSpacing.large),
            )
        }
        if (list.items.isEmpty() && list.unreadable.isEmpty()) {
            Tuck(
                width = 120.dp,
                modifier = Modifier.align(Alignment.CenterHorizontally).padding(top = WhelkSpacing.large),
            )
            Text(
                text = stringResource(R.string.waiting_empty),
                style = WhelkTheme.type.ui(15),
                color = WhelkTheme.colors.foreground,
                modifier = Modifier.fillMaxWidth().padding(WhelkSpacing.large),
            )
        }
        LazyColumn(Modifier.fillMaxSize().testTag("waiting-list")) {
            items(list.items, key = { "${it.conversationId}/${it.requestId}" }) { item ->
                WaitingCard(
                    item = item,
                    answering = "${item.conversationId}/${item.requestId}" in answering,
                    failure = failures["${item.conversationId}/${item.requestId}"],
                    onAnswer = onAnswer,
                    onOpen = onOpen,
                )
            }
        }
    }
}

@StringRes
fun waitLabelText(label: WaitLabel): Int =
    when (label) {
        WaitLabel.SEND -> R.string.waiting_label_send
        WaitLabel.POST -> R.string.waiting_label_post
        WaitLabel.PUSH -> R.string.waiting_label_push
        WaitLabel.OPEN_PR -> R.string.waiting_label_open_pr
        WaitLabel.MERGE -> R.string.waiting_label_merge
        WaitLabel.FETCH -> R.string.waiting_label_fetch
        WaitLabel.ANSWER -> R.string.waiting_label_answer
        WaitLabel.APPROVE -> R.string.waiting_label_approve
    }

@Composable
private fun WaitingCard(
    item: WaitingItem,
    answering: Boolean,
    failure: String?,
    onAnswer: (WaitingItem, PermissionOption) -> Unit,
    onOpen: (String) -> Unit,
) {
    val request =
        remember(item.requestJson) {
            runCatching { WhelkJson.decodeFromString(PermissionRequest.serializer(), item.requestJson) }.getOrNull()
        } ?: return
    Column(
        Modifier.fillMaxWidth().padding(horizontal = WhelkSpacing.large, vertical = WhelkSpacing.medium),
        verticalArrangement = Arrangement.spacedBy(WhelkSpacing.small),
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(
                text = item.sessionTitle,
                style = WhelkTheme.type.ui(15),
                color = WhelkTheme.colors.foreground,
                maxLines = 1,
                modifier =
                    Modifier
                        .weight(1f)
                        .clickable(
                            onClickLabel = stringResource(R.string.waiting_open_session),
                            role = Role.Button,
                        ) { onOpen(item.conversationId) },
            )
            item.askedAtMs?.let { asked ->
                Text(
                    text = relativeTime(asked),
                    style = WhelkTheme.type.data(11),
                    color = WhelkTheme.colors.secondary,
                )
            }
        }
        Text(
            text = stringResource(waitLabelText(item.label)).uppercase(),
            style = WhelkTheme.type.label(),
            color = WhelkTheme.colors.secondary,
            modifier = Modifier.testTag("waiting-label"),
        )
        PermissionCard(request = request, onDecide = { onAnswer(item, it) }, answering = answering)
        failure?.let {
            Text(text = it, style = WhelkTheme.type.ui(13), color = WhelkTheme.colors.failure)
        }
    }
}
