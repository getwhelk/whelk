package app.whelk.ui

import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.material3.minimumInteractiveComponentSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.RectangleShape
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Dialog
import app.whelk.R
import app.whelk.core.conversation.ConversationSection
import app.whelk.core.conversation.groupPinnedThenByDay
import app.whelk.core.storage.Conversation
import app.whelk.core.storage.SearchHit
import app.whelk.core.storage.SearchResults
import app.whelk.ui.components.AccentButton
import app.whelk.ui.components.HairlineDivider
import app.whelk.ui.components.LedgerLabel
import app.whelk.ui.components.LedgerTextField
import app.whelk.ui.components.OutlineButton
import app.whelk.ui.components.Tuck
import app.whelk.ui.theme.WhelkSpacing
import app.whelk.ui.theme.WhelkTheme
import kotlinx.coroutines.delay
import uniffi.whelk_core.DayBucket
import uniffi.whelk_core.HubAway
import uniffi.whelk_core.HubAwayItem
import uniffi.whelk_core.SessionMode
import uniffi.whelk_core.searchMaxConversations
import uniffi.whelk_core.searchMinQueryChars
import java.text.SimpleDateFormat
import java.util.Calendar
import java.util.Locale
import android.text.format.DateFormat as AndroidDateFormat
import app.whelk.core.R as CoreR

data class ConversationAgentState(
    val running: Boolean,
    val needsApproval: Boolean,
)

@Composable
fun ConversationListScreen(
    conversations: List<Conversation>,
    agentStates: Map<String, ConversationAgentState> = emptyMap(),
    onOpen: (Conversation) -> Unit,
    onNewChat: () -> Unit,
    onSettings: () -> Unit,
    onProjects: () -> Unit,
    onHubSessions: () -> Unit,
    onArtifacts: () -> Unit,
    onTogglePin: (Conversation) -> Unit,
    onDelete: (Conversation) -> Unit,
    onRename: (Conversation, String) -> Unit,
    onSearch: suspend (String) -> SearchResults,
    modifier: Modifier = Modifier,
    selectedId: String? = null,
    sidebar: Boolean = false,
    waitingCount: Int? = null,
    onWaiting: () -> Unit = {},
    onOpenBeside: ((Conversation) -> Unit)? = null,
    onStartExample: () -> Unit = {},
    onSyncLink: () -> Unit = {},
    away: HubAway? = null,
    onAwayOpen: (String) -> Unit = {},
) {
    var query by rememberSaveable { mutableStateOf("") }
    var messageHits by remember { mutableStateOf(SearchResults()) }
    var searchFailed by remember { mutableStateOf(false) }

    LaunchedEffect(query) {
        if (query.trim().length < searchMinQueryChars().toInt()) {
            messageHits = SearchResults()
            searchFailed = false
            return@LaunchedEffect
        }
        delay(400)
        runCatching { onSearch(query) }
            .onSuccess {
                messageHits = it
                searchFailed = false
            }.onFailure {
                messageHits = SearchResults()
                searchFailed = true
            }
    }
    var menuFor by remember { mutableStateOf<String?>(null) }
    var confirmDeleteFor by remember { mutableStateOf<String?>(null) }
    var renameFor by remember { mutableStateOf<String?>(null) }

    val matching =
        remember(conversations, query) {
            if (query.isBlank()) {
                conversations
            } else {
                conversations.filter { uniffi.whelk_core.titleMatches(it.title, query) }
            }
        }

    Column(
        modifier
            .fillMaxSize()
            .background(if (sidebar) WhelkTheme.colors.surface else WhelkTheme.colors.background)
            .statusBarsPadding(),
    ) {
        Row(
            Modifier
                .fillMaxWidth()
                .padding(horizontal = WhelkSpacing.large, vertical = WhelkSpacing.medium),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.SpaceBetween,
        ) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(
                    text = stringResource(R.string.app_name),
                    style = WhelkTheme.type.display(28),
                    color = WhelkTheme.colors.foreground,
                )
                SyncIndicator()
            }
            val places =
                listOf(
                    R.string.artifact_gallery to onArtifacts,
                    R.string.projects_title to onProjects,
                    R.string.sessions_title to onHubSessions,
                )
            if (sidebar) {
                Row(
                    modifier = Modifier.weight(1f).padding(start = WhelkSpacing.medium),
                    horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.medium, Alignment.End),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    HeaderLink(R.string.settings, onSettings)
                    PlacesMenu(places)
                }
            } else {
                FlowRow(
                    modifier = Modifier.weight(1f).padding(start = WhelkSpacing.medium),
                    horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.medium, Alignment.End),
                    verticalArrangement = Arrangement.spacedBy(WhelkSpacing.tight),
                ) {
                    (places + (R.string.settings to onSettings)).forEach { (label, onClick) ->
                        HeaderLink(label, onClick)
                    }
                }
            }
        }
        HairlineDivider()

        if (conversations.isNotEmpty()) {
            LedgerTextField(
                value = query,
                onValueChange = { query = it },
                placeholder = stringResource(R.string.conversation_search),
                modifier =
                    Modifier.padding(
                        horizontal = WhelkSpacing.large,
                        vertical = WhelkSpacing.small,
                    ),
            )
        }

        if (conversations.isEmpty()) {
            Column(
                Modifier.weight(1f).fillMaxWidth().padding(WhelkSpacing.gutter),
                verticalArrangement = Arrangement.Center,
                horizontalAlignment = Alignment.CenterHorizontally,
            ) {
                Tuck(width = 120.dp, modifier = Modifier.padding(bottom = WhelkSpacing.medium))
                Text(
                    text = stringResource(R.string.conversations_empty),
                    style = WhelkTheme.type.ui(17),
                    color = WhelkTheme.colors.foreground,
                )
                Text(
                    text = stringResource(R.string.conversations_empty_detail),
                    style = WhelkTheme.type.ui(15),
                    color = WhelkTheme.colors.foreground,
                    modifier = Modifier.padding(top = WhelkSpacing.small),
                )
                AccentButton(
                    label = stringResource(R.string.conversations_empty_start),
                    onClick = onStartExample,
                    modifier =
                        Modifier
                            .padding(top = WhelkSpacing.large)
                            .testTag("empty-start-conversation"),
                )
            }
        } else if (matching.isEmpty() &&
            messageHits.hits.isEmpty() &&
            !searchFailed &&
            !messageHits.truncated
        ) {
            Column(
                Modifier.weight(1f).fillMaxWidth().padding(WhelkSpacing.gutter),
                verticalArrangement = Arrangement.Center,
                horizontalAlignment = Alignment.CenterHorizontally,
            ) {
                Text(
                    text = stringResource(R.string.conversation_search_none, query.trim()),
                    style = WhelkTheme.type.ui(15),
                    color = WhelkTheme.colors.foreground,
                )
            }
        } else {
            val labels = sectionLabels()
            val messagesLabel = stringResource(R.string.conversation_search_messages)
            val youLabel = stringResource(CoreR.string.export_speaker_you)
            val assistantLabel = stringResource(CoreR.string.export_speaker_assistant)
            val searchFailureSentence = stringResource(R.string.conversation_search_failed)
            val searchTruncatedSentence =
                stringResource(
                    R.string.conversation_search_truncated,
                    searchMaxConversations().toInt(),
                )
            val conversationsById = remember(conversations) { conversations.associateBy { it.id } }
            val sections =
                groupPinnedThenByDay(matching).map { (section, items) ->
                    labelFor(section, labels) to items
                }
            LazyColumn(Modifier.weight(1f)) {
                item(key = "chats-masthead") {
                    Row(
                        Modifier.padding(
                            start = WhelkSpacing.large,
                            end = WhelkSpacing.large,
                            top = WhelkSpacing.small,
                            bottom = WhelkSpacing.tight,
                        ),
                        verticalAlignment = Alignment.Bottom,
                        horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.small),
                    ) {
                        Text(
                            text = stringResource(R.string.conversation_list_title),
                            style = WhelkTheme.type.title(26),
                            color = WhelkTheme.colors.foreground,
                        )
                        val countLabel =
                            pluralStringResource(R.plurals.conversation_count, conversations.size, conversations.size)
                        Text(
                            text = "${conversations.size}",
                            style = WhelkTheme.type.data(13),
                            color = WhelkTheme.colors.secondary,
                            modifier =
                                Modifier
                                    .padding(bottom = 3.dp)
                                    .semantics { contentDescription = countLabel },
                        )
                    }
                }
                item(key = "sync-invite") { SyncCircleInvite(onSyncLink = onSyncLink) }
                if (waitingCount != null) {
                    item(key = "waiting-entry") { WaitingEntry(waitingCount, onWaiting) }
                }
                away?.let { summary ->
                    val rows =
                        summary.finished.map { "Finished" to it } +
                            summary.waiting.map { "Waiting" to it } +
                            summary.approvals.map { "Approval" to it } +
                            summary.facts.map { "Fact" to it }
                    if (rows.isNotEmpty()) {
                        item(key = "while-away") {
                            Column {
                                LedgerLabel(
                                    stringResource(R.string.while_away_header),
                                    Modifier.padding(
                                        start = WhelkSpacing.large,
                                        top = WhelkSpacing.listHeaderTop,
                                        bottom = WhelkSpacing.listHeaderBottom,
                                    ),
                                )
                                rows.forEach { (category, entry) ->
                                    AwayRow(category, entry) { onAwayOpen(entry.link) }
                                }
                            }
                        }
                    }
                }
                sections.forEach { (day, items) ->
                    item(key = "header-$day") {
                        LedgerLabel(
                            day,
                            Modifier.padding(
                                start = WhelkSpacing.large,
                                top = WhelkSpacing.listHeaderTop,
                                bottom = WhelkSpacing.listHeaderBottom,
                            ),
                        )
                    }
                    items(items, key = { it.id }) { conversation ->
                        ConversationRow(
                            conversation,
                            agentState = agentStates[conversation.id],
                            selected = if (sidebar) conversation.id == selectedId else null,
                            onClick = { onOpen(conversation) },
                            onLongClick = { menuFor = conversation.id },
                            menuOpen = menuFor == conversation.id,
                            onDismissMenu = { menuFor = null },
                            onOpenBeside =
                                onOpenBeside?.takeIf { conversation.id != selectedId }?.let { open ->
                                    {
                                        menuFor = null
                                        open(conversation)
                                    }
                                },
                            onTogglePin = {
                                menuFor = null
                                onTogglePin(conversation)
                            },
                            onRename = {
                                menuFor = null
                                renameFor = conversation.id
                            },
                            onDelete = {
                                menuFor = null
                                confirmDeleteFor = conversation.id
                            },
                        )
                        HairlineDivider()
                    }
                }

                if (searchFailed) {
                    item(key = "search-failed") {
                        Text(
                            text = searchFailureSentence,
                            style = WhelkTheme.type.ui(13),
                            color = WhelkTheme.colors.failure,
                            modifier =
                                Modifier.padding(
                                    horizontal = WhelkSpacing.large,
                                    vertical = WhelkSpacing.small,
                                ),
                        )
                    }
                }
                if (messageHits.hits.isNotEmpty()) {
                    item(key = "header-messages") {
                        LedgerLabel(
                            messagesLabel,
                            Modifier.padding(
                                start = WhelkSpacing.large,
                                top = WhelkSpacing.listHeaderTop,
                                bottom = WhelkSpacing.listHeaderBottom,
                            ),
                        )
                    }
                    items(messageHits.hits) { hit ->
                        SearchHitRow(
                            hit = hit,
                            speaker =
                                when (hit.role) {
                                    "user" -> youLabel
                                    "assistant" -> assistantLabel
                                    else -> hit.role
                                },
                            onClick = {
                                conversationsById[hit.conversationId]?.let(onOpen)
                            },
                        )
                        HairlineDivider()
                    }
                }
                if (messageHits.truncated) {
                    item(key = "search-truncated") {
                        Text(
                            text = searchTruncatedSentence,
                            style = WhelkTheme.type.ui(12),
                            color = WhelkTheme.colors.secondary,
                            modifier =
                                Modifier.padding(
                                    horizontal = WhelkSpacing.large,
                                    vertical = WhelkSpacing.small,
                                ),
                        )
                    }
                }
            }
        }

        confirmDeleteFor?.let { id ->
            val target = conversations.firstOrNull { it.id == id }
            if (target == null) {
                confirmDeleteFor = null
            } else {
                DeleteConversationDialog(
                    conversation = target,
                    onConfirm = {
                        confirmDeleteFor = null
                        onDelete(target)
                    },
                    onDismiss = { confirmDeleteFor = null },
                )
            }
        }

        renameFor?.let { id ->
            val target = conversations.firstOrNull { it.id == id }
            if (target == null) {
                renameFor = null
            } else {
                RenameConversationDialog(
                    conversation = target,
                    onConfirm = { title ->
                        renameFor = null
                        onRename(target, title)
                    },
                    onDismiss = { renameFor = null },
                )
            }
        }

        Row(
            Modifier
                .fillMaxWidth()
                .padding(WhelkSpacing.large),
            horizontalArrangement = Arrangement.End,
        ) {
            AccentButton(label = stringResource(R.string.new_chat), onClick = onNewChat)
        }
    }
}

@Composable
private fun HeaderLink(
    label: Int,
    onClick: () -> Unit,
) {
    Text(
        text = stringResource(label),
        style = WhelkTheme.type.ui(15),
        color = WhelkTheme.colors.accent,
        modifier =
            Modifier
                .minimumInteractiveComponentSize()
                .clickable(onClick = onClick, role = Role.Button),
    )
}

@Composable
private fun PlacesMenu(places: List<Pair<Int, () -> Unit>>) {
    var open by remember { mutableStateOf(false) }
    val moreLabel = stringResource(R.string.a11y_conversation_list_more)
    Box {
        Text(
            text = "⋯",
            style = WhelkTheme.type.ui(17),
            color = WhelkTheme.colors.accent,
            modifier =
                Modifier
                    .minimumInteractiveComponentSize()
                    .clickable(onClick = { open = true }, role = Role.Button)
                    .semantics { contentDescription = moreLabel },
        )
        DropdownMenu(
            expanded = open,
            onDismissRequest = { open = false },
            containerColor = WhelkTheme.colors.surface,
        ) {
            places.forEach { (label, onClick) ->
                DropdownMenuItem(
                    text = {
                        Text(
                            text = stringResource(label),
                            style = WhelkTheme.type.ui(15),
                            color = WhelkTheme.colors.foreground,
                        )
                    },
                    onClick = {
                        open = false
                        onClick()
                    },
                )
            }
        }
    }
}

@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun ConversationRow(
    conversation: Conversation,
    agentState: ConversationAgentState?,
    selected: Boolean?,
    onClick: () -> Unit,
    onLongClick: () -> Unit,
    menuOpen: Boolean,
    onDismissMenu: () -> Unit,
    onOpenBeside: (() -> Unit)?,
    onTogglePin: () -> Unit,
    onRename: () -> Unit,
    onDelete: () -> Unit,
) {
    val isWork = conversation.mode == SessionMode.WORK
    val status = rowStatus(isWork, agentState)
    val ground = WhelkTheme.colors.background
    val rule = WhelkTheme.colors.accent
    Row(
        Modifier
            .fillMaxWidth()
            .then(if (selected == null) Modifier else Modifier.semantics { this.selected = selected })
            .drawBehind {
                if (selected != true) return@drawBehind
                drawRect(ground)
                val width = WhelkSpacing.accentRule.toPx()
                val left = if (layoutDirection == LayoutDirection.Ltr) 0f else size.width - width
                drawRect(rule, topLeft = Offset(left, 0f), size = Size(width, size.height))
            }.combinedClickable(
                role = Role.Button,
                onClick = onClick,
                onLongClick = onLongClick,
                onLongClickLabel = stringResource(R.string.conversation_actions, conversation.title),
            ).padding(horizontal = WhelkSpacing.large, vertical = WhelkSpacing.listRowVertical),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        Box(
            Modifier
                .size(30.dp)
                .background(WhelkTheme.colors.background, RectangleShape)
                .border(WhelkSpacing.hairline, WhelkTheme.colors.hairline, RectangleShape),
            contentAlignment = Alignment.Center,
        ) {
            Icon(
                painter =
                    painterResource(
                        if (isWork) R.drawable.ic_kind_work else R.drawable.ic_kind_chat,
                    ),
                contentDescription = null,
                tint = if (isWork) WhelkTheme.colors.work else WhelkTheme.colors.secondary,
                modifier = Modifier.size(14.dp),
            )
        }

        Column(Modifier.weight(1f)) {
            Text(
                text = conversation.title,
                style = WhelkTheme.type.ui(15),
                fontWeight = FontWeight.Medium,
                color = WhelkTheme.colors.foreground,
                maxLines = 1,
            )
            Row(
                modifier = Modifier.padding(top = 2.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(5.dp),
            ) {
                if (status != null) {
                    Text(
                        text = status.first,
                        style = WhelkTheme.type.ui(11),
                        color = status.second,
                        maxLines = 1,
                    )
                    Text(
                        text = "·",
                        style = WhelkTheme.type.ui(11),
                        color = WhelkTheme.colors.secondary,
                    )
                }
                Text(
                    text = relativeUpdatedAt(conversation.updatedAt),
                    style = WhelkTheme.type.data(11).copy(letterSpacing = 0.6.sp),
                    color = WhelkTheme.colors.secondary,
                    maxLines = 1,
                )
            }
        }

        if (conversation.pinned) {
            val pinnedLabel = stringResource(R.string.conversation_pinned)
            Text(
                text = "◆",
                style = WhelkTheme.type.ui(11),
                color = WhelkTheme.colors.accent,
                modifier = Modifier.semantics { contentDescription = pinnedLabel },
            )
        }

        DropdownMenu(
            expanded = menuOpen,
            onDismissRequest = onDismissMenu,
            containerColor = WhelkTheme.colors.surface,
        ) {
            if (onOpenBeside != null) {
                DropdownMenuItem(
                    text = {
                        Text(
                            text = stringResource(R.string.conversation_open_beside),
                            style = WhelkTheme.type.ui(15),
                            color = WhelkTheme.colors.foreground,
                        )
                    },
                    onClick = onOpenBeside,
                )
            }
            DropdownMenuItem(
                text = {
                    Text(
                        text =
                            stringResource(
                                if (conversation.pinned) {
                                    R.string.conversation_unpin
                                } else {
                                    R.string.conversation_pin
                                },
                            ),
                        style = WhelkTheme.type.ui(15),
                        color = WhelkTheme.colors.foreground,
                    )
                },
                onClick = onTogglePin,
            )
            DropdownMenuItem(
                text = {
                    Text(
                        text = stringResource(R.string.conversation_rename),
                        style = WhelkTheme.type.ui(15),
                        color = WhelkTheme.colors.foreground,
                    )
                },
                onClick = onRename,
            )
            DropdownMenuItem(
                text = {
                    Text(
                        text = stringResource(R.string.conversation_delete),
                        style = WhelkTheme.type.ui(15),
                        color = WhelkTheme.colors.failure,
                    )
                },
                onClick = onDelete,
            )
        }
    }
}

@Composable
private fun rowStatus(
    isWork: Boolean,
    state: ConversationAgentState?,
): Pair<String, Color>? {
    if (!isWork) return null
    return when {
        state?.needsApproval == true ->
            stringResource(R.string.conversation_status_waiting) to WhelkTheme.colors.accent
        state?.running == true ->
            stringResource(R.string.conversation_status_working) to WhelkTheme.colors.work
        else -> null
    }
}

private fun relativeUpdatedAt(epochMs: Long): String = relativeTime(epochMs).uppercase(Locale.getDefault())

@Composable
private fun RenameConversationDialog(
    conversation: Conversation,
    onConfirm: (String) -> Unit,
    onDismiss: () -> Unit,
) {
    var title by remember(conversation.id) { mutableStateOf(conversation.title) }
    Dialog(onDismissRequest = onDismiss) {
        Column(
            Modifier
                .background(WhelkTheme.colors.surface, RectangleShape)
                .border(WhelkSpacing.hairline, WhelkTheme.colors.hairlineEmphasis, RectangleShape)
                .padding(WhelkSpacing.large),
            verticalArrangement = Arrangement.spacedBy(WhelkSpacing.medium),
        ) {
            Text(
                text = stringResource(R.string.conversation_rename_title),
                style = WhelkTheme.type.title(19),
                color = WhelkTheme.colors.foreground,
            )
            Text(
                text = stringResource(R.string.conversation_rename_body),
                style = WhelkTheme.type.ui(15),
                color = WhelkTheme.colors.foreground,
            )
            LedgerTextField(
                value = title,
                onValueChange = { title = it },
                placeholder = stringResource(R.string.conversation_rename_placeholder),
            )
            Row(horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.small)) {
                OutlineButton(
                    label = stringResource(R.string.conversation_rename_cancel),
                    onClick = onDismiss,
                )
                OutlineButton(
                    label = stringResource(R.string.conversation_rename_confirm),
                    enabled = title.isNotBlank() && title.trim() != conversation.title,
                    onClick = { onConfirm(title.trim()) },
                )
            }
        }
    }
}

@Composable
private fun DeleteConversationDialog(
    conversation: Conversation,
    onConfirm: () -> Unit,
    onDismiss: () -> Unit,
) {
    Dialog(onDismissRequest = onDismiss) {
        Column(
            Modifier
                .background(WhelkTheme.colors.surface, RectangleShape)
                .border(WhelkSpacing.hairline, WhelkTheme.colors.hairlineEmphasis, RectangleShape)
                .padding(WhelkSpacing.large),
            verticalArrangement = Arrangement.spacedBy(WhelkSpacing.medium),
        ) {
            Text(
                text = stringResource(R.string.conversation_delete_title, conversation.title),
                style = WhelkTheme.type.title(19),
                color = WhelkTheme.colors.foreground,
            )
            Text(
                text = stringResource(R.string.conversation_delete_body),
                style = WhelkTheme.type.ui(15),
                color = WhelkTheme.colors.foreground,
            )
            if (conversation.agentHarness != null) {
                Text(
                    text = stringResource(R.string.conversation_delete_armed),
                    style = WhelkTheme.type.ui(15),
                    color = WhelkTheme.colors.foreground,
                )
            }
            Row(horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.small)) {
                OutlineButton(
                    label = stringResource(R.string.conversation_delete_cancel),
                    onClick = onDismiss,
                )
                OutlineButton(
                    label = stringResource(R.string.conversation_delete_confirm),
                    onClick = onConfirm,
                )
            }
        }
    }
}

@Composable
private fun sectionLabels(): SectionLabels =
    SectionLabels(
        pinned = stringResource(CoreR.string.conversation_group_pinned),
        today = stringResource(CoreR.string.conversation_group_today),
        yesterday = stringResource(CoreR.string.conversation_group_yesterday),
        previousSevenDays = stringResource(CoreR.string.conversation_group_previous_seven_days),
        previousThirtyDays = stringResource(CoreR.string.conversation_group_previous_thirty_days),
    )

private data class SectionLabels(
    val pinned: String,
    val today: String,
    val yesterday: String,
    val previousSevenDays: String,
    val previousThirtyDays: String,
)

private fun labelFor(
    section: ConversationSection,
    labels: SectionLabels,
): String =
    when (section) {
        is ConversationSection.Pinned -> labels.pinned
        is ConversationSection.Day ->
            when (val bucket = section.bucket) {
                is DayBucket.Today -> labels.today
                is DayBucket.Yesterday -> labels.yesterday
                is DayBucket.PreviousSevenDays -> labels.previousSevenDays
                is DayBucket.PreviousThirtyDays -> labels.previousThirtyDays
                is DayBucket.Month -> monthLabel(bucket.year, bucket.month.toInt())
            }
    }

private fun monthLabel(
    year: Int,
    month: Int,
): String {
    val locale = Locale.getDefault()
    val calendar =
        Calendar.getInstance().apply {
            clear()
            set(Calendar.YEAR, year)
            set(Calendar.MONTH, month - 1)
        }
    val currentYear = Calendar.getInstance().get(Calendar.YEAR)
    val skeleton = if (year == currentYear) "LLLL" else "LLLLy"
    val pattern = AndroidDateFormat.getBestDateTimePattern(locale, skeleton)
    return SimpleDateFormat(pattern, locale).format(calendar.time)
}

@Composable
private fun SearchHitRow(
    hit: SearchHit,
    speaker: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
) {
    Column(
        modifier
            .fillMaxWidth()
            .clickable(role = Role.Button, onClick = onClick)
            .padding(horizontal = WhelkSpacing.large, vertical = WhelkSpacing.medium),
    ) {
        Row(
            Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(
                text = hit.conversationTitle,
                style = WhelkTheme.type.ui(15),
                color = WhelkTheme.colors.foreground,
                maxLines = 1,
            )
            Text(
                text = speaker.uppercase(),
                style = WhelkTheme.type.data(11),
                color = WhelkTheme.colors.secondary,
                maxLines = 1,
            )
        }
        Text(
            text = hit.snippet,
            style = WhelkTheme.type.ui(13),
            color = WhelkTheme.colors.foreground,
            maxLines = 2,
            modifier = Modifier.padding(top = WhelkSpacing.tight),
        )
    }
}

@Composable
private fun WaitingEntry(
    count: Int,
    onClick: () -> Unit,
) {
    val description = stringResource(R.string.waiting_entry_description, count)
    Row(
        Modifier
            .fillMaxWidth()
            .clickable(role = Role.Button, onClick = onClick)
            .semantics(mergeDescendants = true) { contentDescription = description }
            .testTag("waiting-entry")
            .padding(horizontal = WhelkSpacing.large, vertical = WhelkSpacing.medium),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.medium),
    ) {
        Text(
            text = stringResource(R.string.conversation_status_waiting),
            style = WhelkTheme.type.ui(15),
            color = if (count > 0) WhelkTheme.colors.accent else WhelkTheme.colors.foreground,
            modifier = Modifier.weight(1f),
        )
        Text(text = "$count", style = WhelkTheme.type.data(13), color = WhelkTheme.colors.secondary)
    }
}

@Composable
private fun AwayRow(
    category: String,
    item: HubAwayItem,
    onOpen: () -> Unit,
) {
    Column(
        Modifier
            .fillMaxWidth()
            .clickable(role = Role.Button, onClick = onOpen)
            .testTag("away-row")
            .padding(horizontal = WhelkSpacing.large, vertical = WhelkSpacing.small),
    ) {
        Text(text = item.title, style = WhelkTheme.type.ui(15), color = WhelkTheme.colors.foreground)
        Text(
            text = if (item.detail.isEmpty()) category else "$category · ${item.detail}",
            style = WhelkTheme.type.ui(12),
            color = WhelkTheme.colors.secondary,
        )
    }
}
