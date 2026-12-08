package app.whelk.ui.chat

import android.content.Intent
import android.text.format.DateUtils
import androidx.compose.animation.animateContentSize
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.keyframes
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.DisableSelection
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.material3.minimumInteractiveComponentSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.RectangleShape
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.whelk.R
import app.whelk.core.adapter.MessageAttachment
import app.whelk.core.event.ActionReversibility
import app.whelk.core.event.ChildSessionView
import app.whelk.core.event.ErrorReason
import app.whelk.core.event.ModelView
import app.whelk.core.event.ModelViewLine
import app.whelk.core.event.PermissionOption
import app.whelk.core.event.PermissionOptionKind
import app.whelk.core.event.PermissionRequest
import app.whelk.core.event.Role
import app.whelk.core.event.Segment
import app.whelk.core.event.SessionError
import app.whelk.core.event.SnapshotLimit
import app.whelk.core.event.StopReason
import app.whelk.core.event.ToolCallStatus
import app.whelk.core.event.ToolCallView
import app.whelk.core.event.ToolResultPart
import app.whelk.core.event.TranscriptMessage
import app.whelk.core.event.VerdictKind
import app.whelk.core.event.modelViewLines
import app.whelk.core.event.progressLabel
import app.whelk.ui.components.HairlineDivider
import app.whelk.ui.components.LedgerLabel
import app.whelk.ui.components.MarkdownText
import app.whelk.ui.components.OutlineButton
import app.whelk.ui.relativeTime
import app.whelk.ui.theme.WhelkSpacing
import app.whelk.ui.theme.WhelkTheme
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext
import uniffi.whelk_core.BrainCall
import uniffi.whelk_core.brainAnswer
import uniffi.whelk_core.describeToolArgs
import uniffi.whelk_core.liveOutputShownLines
import uniffi.whelk_core.liveOutputTail
import uniffi.whelk_core.looksLikeDiff
import java.text.DateFormat
import java.util.Date
import kotlin.math.roundToInt
import androidx.compose.ui.semantics.Role as SemanticsRole
import app.whelk.core.R as CoreR

@Composable
fun MessageView(
    message: TranscriptMessage,
    modifier: Modifier = Modifier,
    attachments: List<MessageAttachment> = emptyList(),
    loadBytes: suspend (String) -> ByteArray? = { null },
    onFork: (() -> Unit)? = null,
    onJudge: ((VerdictKind) -> Unit)? = null,
    brainCalls: List<BrainCall> = emptyList(),
    onOpenChild: ((ChildSessionView) -> Unit)? = null,
    fold: FoldedView? = null,
    awaitingPermissionCallId: String? = null,
    askedByOwner: Boolean = false,
) {
    SelectionContainer {
        when (message.role) {
            Role.USER -> UserMessage(message, modifier, attachments, loadBytes, askedByOwner)
            else ->
                AssistantMessage(
                    message,
                    modifier,
                    onFork,
                    onJudge,
                    brainCalls,
                    onOpenChild,
                    fold,
                    awaitingPermissionCallId,
                )
        }
    }
}

data class FoldedView(
    val shownSteps: List<UInt>,
    val showsMeta: Boolean,
    val answer: String,
)

@Composable
private fun UserMessage(
    message: TranscriptMessage,
    modifier: Modifier = Modifier,
    attachments: List<MessageAttachment> = emptyList(),
    loadBytes: suspend (String) -> ByteArray? = { null },
    askedByOwner: Boolean = false,
) {
    Column(
        modifier
            .fillMaxWidth()
            .dragTextOut(CLIP_LABEL, message.text),
        horizontalAlignment = Alignment.End,
    ) {
        attachments.forEach { attachment -> SentAttachment(attachment, loadBytes) }

        if (message.text.isNotEmpty()) {
            DisableSelection {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    message.startedAtMs?.let { MessageTime(it) }
                    Text(
                        text = stringResource(if (askedByOwner) R.string.message_owner else R.string.message_you),
                        style = WhelkTheme.type.data(10).copy(letterSpacing = 1.6.sp),
                        color = WhelkTheme.colors.secondary,
                        modifier =
                            Modifier
                                .padding(start = WhelkSpacing.small)
                                .clearAndSetSemantics { },
                    )
                }
            }
            Box(
                Modifier
                    .widthIn(max = 320.dp)
                    .background(WhelkTheme.colors.seal, RoundedCornerShape(WhelkSpacing.radius))
                    .padding(horizontal = WhelkSpacing.large, vertical = WhelkSpacing.medium),
            ) {
                Text(
                    text = message.text,
                    style = WhelkTheme.type.ui(17),
                    color = WhelkTheme.colors.sealText,
                )
            }
            MentionBadges(message)
        }
    }
}

@Composable
private fun snapshotLimitSentence(limit: SnapshotLimit): String =
    when (limit) {
        SnapshotLimit.NONE -> ""
        SnapshotLimit.BYTES -> stringResource(CoreR.string.snapshot_limit_bytes)
        SnapshotLimit.FILES -> stringResource(CoreR.string.snapshot_limit_files)
        SnapshotLimit.BINARY -> stringResource(CoreR.string.snapshot_limit_binary)
        SnapshotLimit.EXCLUDED -> stringResource(CoreR.string.snapshot_limit_excluded)
        SnapshotLimit.UNKNOWN -> stringResource(CoreR.string.snapshot_limit_unknown)
    }

@Composable
private fun MentionBadges(message: TranscriptMessage) {
    if (message.mentions.isEmpty()) return
    Column(horizontalAlignment = Alignment.End) {
        for (snapshot in message.mentions) {
            val limit = snapshotLimitSentence(snapshot.limit)
            Text(
                text =
                    buildString {
                        append("@")
                        append(snapshot.mention)
                        append(" · ")
                        append(snapshot.files.size)
                        append(" file(s)")
                        if (limit.isNotEmpty()) {
                            append(" · ")
                            append(limit)
                        }
                    },
                style = WhelkTheme.type.data(10),
                color = WhelkTheme.colors.secondary,
            )
        }
    }
}

@Composable
private fun SentAttachment(
    attachment: MessageAttachment,
    loadBytes: suspend (String) -> ByteArray?,
) {
    val bitmap by produceState<ImageBitmap?>(null, attachment.id) {
        if (attachment.kind != MessageAttachment.Kind.IMAGE) return@produceState
        value =
            withContext(Dispatchers.Default) {
                runCatching { loadBytes(attachment.id)?.let(::decodeThumbnail)?.asImageBitmap() }.getOrNull()
            }
    }

    when {
        bitmap != null ->
            Image(
                bitmap = bitmap!!,
                contentDescription =
                    attachment.filename ?: stringResource(R.string.attachment_image),
                modifier =
                    Modifier
                        .padding(bottom = WhelkSpacing.small)
                        .widthIn(max = 220.dp)
                        .heightIn(max = 280.dp)
                        .border(WhelkSpacing.hairline, WhelkTheme.colors.hairlineEmphasis),
                contentScale = ContentScale.Crop,
            )

        else ->
            Box(
                Modifier
                    .padding(bottom = WhelkSpacing.small)
                    .widthIn(max = 320.dp)
                    .background(WhelkTheme.colors.surface)
                    .border(WhelkSpacing.hairline, WhelkTheme.colors.hairlineEmphasis)
                    .padding(horizontal = WhelkSpacing.large, vertical = WhelkSpacing.medium),
            ) {
                Text(
                    text = attachment.filename ?: stringResource(R.string.attachment_unnamed),
                    style = WhelkTheme.type.data(12),
                    color = WhelkTheme.colors.secondary,
                )
            }
    }
}

private fun decodeThumbnail(bytes: ByteArray): android.graphics.Bitmap? {
    val bounds =
        android.graphics.BitmapFactory
            .Options()
            .apply { inJustDecodeBounds = true }
    android.graphics.BitmapFactory.decodeByteArray(bytes, 0, bytes.size, bounds)
    var sample = 1
    while (bounds.outWidth / sample > TARGET_THUMBNAIL_PX || bounds.outHeight / sample > TARGET_THUMBNAIL_PX) {
        sample *= 2
    }
    return android.graphics.BitmapFactory.decodeByteArray(
        bytes,
        0,
        bytes.size,
        android.graphics.BitmapFactory
            .Options()
            .apply { inSampleSize = sample },
    )
}

private const val TARGET_THUMBNAIL_PX = 720

@Composable
private fun AssistantMessage(
    message: TranscriptMessage,
    modifier: Modifier = Modifier,
    onFork: (() -> Unit)? = null,
    onJudge: ((VerdictKind) -> Unit)? = null,
    brainCalls: List<BrainCall> = emptyList(),
    onOpenChild: ((ChildSessionView) -> Unit)? = null,
    fold: FoldedView? = null,
    awaitingPermissionCallId: String? = null,
) {
    Column(
        modifier
            .fillMaxWidth()
            .dragTextOut(CLIP_LABEL, fold?.answer ?: message.text),
    ) {
        if (fold?.showsMeta != false && (onFork != null || onJudge != null)) {
            DisableSelection {
                Row(
                    Modifier.fillMaxWidth().padding(bottom = WhelkSpacing.tight),
                    horizontalArrangement = Arrangement.End,
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    TurnOptions(onFork, onJudge, fold?.answer)
                }
            }
        }

        val shown = fold?.shownSteps?.map { it.toInt() } ?: message.segments.indices.toList()
        shown.forEach { index ->
            val segment = message.segments[index]
            val isLastSegment = index == message.segments.lastIndex
            when (segment) {
                is Segment.Text -> {
                    MarkdownText(segment.text)
                    if (message.isStreaming && isLastSegment && message.role == Role.ASSISTANT && fold == null) {
                        StreamingCaret()
                    }
                }

                is Segment.Reasoning ->
                    ReasoningBlock(
                        text = segment.text,
                        isActive = message.isStreaming && isLastSegment,
                    )

                is Segment.Tool ->
                    ToolCallCard(
                        segment.view,
                        awaitingPermission = awaitingPermissionCallId == segment.view.id,
                        onOpenChild = onOpenChild,
                    )
            }
        }

        val cited = remember(message, brainCalls) { message.citedBrainFacts(brainCalls) }
        if (cited.isNotEmpty()) BrainFacts(cited, cited = true)

        if (message.isStreaming && message.segments.isEmpty() && fold == null) {
            StreamingIndicator()
        }

        if (message.role == Role.ASSISTANT && message.isStreaming) {
            TurnProgressLine(message)
        }

        message.error?.let { ErrorNotice(it) }

        if (!message.isStreaming && fold?.showsMeta != false) {
            MessageFooter(message)
            SourceRow(message, fold?.answer ?: message.text)
        }
    }
}

@Composable
private fun SourceRow(
    message: TranscriptMessage,
    answer: String?,
) {
    val clipboard = LocalClipboardManager.current
    val context = LocalContext.current
    val sourceCount =
        remember(message) {
            message.segments
                .mapNotNull { segment ->
                    (segment as? Segment.Tool)?.view?.source?.let { if (it.badged) it.connectorId else null }
                }.toSet()
                .size
        }
    DisableSelection {
        Row(
            Modifier.fillMaxWidth().padding(top = WhelkSpacing.tight),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.medium),
        ) {
            if (!answer.isNullOrEmpty()) {
                SourceAction(stringResource(R.string.answer_copy)) {
                    clipboard.setText(AnnotatedString(answer))
                }
                SourceAction(stringResource(R.string.answer_share)) {
                    val send =
                        Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, answer)
                    context.startActivity(Intent.createChooser(send, null))
                }
            }
            Spacer(Modifier.weight(1f))
            if (sourceCount > 0) {
                Text(
                    text = stringResource(R.string.source_count, sourceCount),
                    style = WhelkTheme.type.data(10),
                    color = WhelkTheme.colors.secondary,
                )
            }
        }
    }
}

@Composable
private fun SourceAction(
    label: String,
    onClick: () -> Unit,
) {
    Text(
        text = label,
        style = WhelkTheme.type.ui(13),
        color = WhelkTheme.colors.secondary,
        modifier =
            Modifier
                .minimumInteractiveComponentSize()
                .clickable(onClick = onClick, role = SemanticsRole.Button),
    )
}

internal data class FooterText(
    val collapsed: String,
    val expanded: String,
)

internal fun footerRate(message: TranscriptMessage): Int? {
    val completion = message.usage?.completionTokens ?: return null
    val first = message.firstDeltaAtMs ?: return null
    val ended = message.endedAtMs ?: return null
    if (ended <= first) return null
    return (completion / ((ended - first) / 1000.0)).roundToInt()
}

internal fun messageFooterText(
    model: String?,
    serverLabel: String?,
    tokensText: String?,
    rate: Int?,
    collapsedStop: String?,
    expandedStop: String?,
): FooterText {
    val collapsed =
        listOfNotNull(model, collapsedStop)
            .filter { it.isNotEmpty() }
            .joinToString(" · ")
    val tokensPart = tokensText?.let { if (rate != null) "$it · $rate tok/s" else it }
    val expanded =
        listOfNotNull(model, serverLabel, tokensPart, expandedStop)
            .filter { it.isNotEmpty() }
            .joinToString(" · ")
    return FooterText(collapsed, expanded)
}

@Composable
private fun MessageFooter(message: TranscriptMessage) {
    val tokensText = message.usage?.totalTokens?.let { stringResource(R.string.message_tokens, it) }
    val serverLabel = message.server?.let { stringResource(R.string.permission_on_host, it) }
    val collapsedStop =
        if (message.stopReason == StopReason.CANCELLED) stringResource(R.string.footer_stopped) else null
    val expandedStop =
        when (message.stopReason) {
            StopReason.CANCELLED -> stringResource(R.string.footer_stopped)
            StopReason.LENGTH -> stringResource(R.string.footer_length_limit)
            else -> null
        }
    val footer =
        messageFooterText(
            message.model,
            serverLabel,
            tokensText,
            footerRate(message),
            collapsedStop,
            expandedStop,
        )
    if (footer.expanded.isEmpty() && message.startedAtMs == null) return

    var expanded by rememberSaveable(message.id) { mutableStateOf(false) }
    val hint =
        stringResource(
            if (expanded) R.string.footer_detail_hide else R.string.footer_detail_show,
        )
    DisableSelection {
        Row(
            Modifier.fillMaxWidth().padding(top = WhelkSpacing.tight).animateContentSize(),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Row(Modifier.weight(1f), verticalAlignment = Alignment.CenterVertically) {
                if (expanded) {
                    Text(
                        text = footer.expanded,
                        style = WhelkTheme.type.data(11),
                        color = WhelkTheme.colors.secondary,
                    )
                } else {
                    message.model?.takeIf { it.isNotEmpty() }?.let { model ->
                        Text(
                            text = model,
                            style = WhelkTheme.type.data(11),
                            color = WhelkTheme.colors.secondary,
                            maxLines = 1,
                            overflow = TextOverflow.MiddleEllipsis,
                            modifier = Modifier.weight(1f, fill = false),
                        )
                    }
                    collapsedStop?.let { stop ->
                        Text(
                            text = "· $stop",
                            style = WhelkTheme.type.data(11),
                            color = WhelkTheme.colors.secondary,
                            maxLines = 1,
                            modifier = Modifier.padding(start = WhelkSpacing.tight),
                        )
                    }
                }
            }
            message.startedAtMs?.let { MessageTime(it) }
            Text(
                text = if (expanded) "⌃" else "⌄",
                style = WhelkTheme.type.ui(17),
                color = if (expanded) WhelkTheme.colors.accent else WhelkTheme.colors.secondary,
                modifier =
                    Modifier
                        .padding(start = WhelkSpacing.tight)
                        .minimumInteractiveComponentSize()
                        .clickable(role = SemanticsRole.Button) { expanded = !expanded }
                        .semantics { contentDescription = hint },
            )
        }
    }
}

@Composable
private fun MessageTime(startedAtMs: Long) {
    var absolute by rememberSaveable { mutableStateOf(false) }
    var now by remember { mutableLongStateOf(System.currentTimeMillis()) }
    LaunchedEffect(absolute) {
        while (!absolute) {
            delay(60_000)
            now = System.currentTimeMillis()
        }
    }

    val text =
        if (absolute) {
            DateFormat.getDateTimeInstance(DateFormat.MEDIUM, DateFormat.SHORT).format(Date(startedAtMs))
        } else {
            relativeTime(startedAtMs, now)
        }
    val spoken = stringResource(R.string.a11y_message_time, text)
    val hint = stringResource(R.string.a11y_message_time_hint)
    Text(
        text = text,
        style = WhelkTheme.type.data(11),
        color = WhelkTheme.colors.secondary,
        modifier =
            Modifier
                .padding(top = WhelkSpacing.tight)
                .minimumInteractiveComponentSize()
                .clickable(role = SemanticsRole.Button) { absolute = !absolute }
                .semantics { contentDescription = "$spoken $hint" },
    )
}

@Composable
private fun TurnProgressLine(message: TranscriptMessage) {
    var now by remember { mutableLongStateOf(System.currentTimeMillis()) }
    LaunchedEffect(message.id) {
        while (true) {
            now = System.currentTimeMillis()
            delay(1_000)
        }
    }
    val label = message.progressLabel(now) ?: return
    Text(
        text = label,
        style = WhelkTheme.type.data(11),
        color = WhelkTheme.colors.secondary,
        modifier = Modifier.padding(top = WhelkSpacing.tight),
    )
}

@Composable
private fun TurnOptions(
    onFork: (() -> Unit)?,
    onJudge: ((VerdictKind) -> Unit)?,
    answer: String?,
) {
    var open by remember { mutableStateOf(false) }
    val clipboard = LocalClipboardManager.current
    val context = LocalContext.current
    val label = stringResource(R.string.a11y_turn_options)
    Box {
        Text(
            text = "⋯",
            style = WhelkTheme.type.ui(17),
            color = if (open) WhelkTheme.colors.accent else WhelkTheme.colors.secondary,
            modifier =
                Modifier
                    .minimumInteractiveComponentSize()
                    .clickable(onClick = { open = true }, role = SemanticsRole.Button)
                    .semantics { contentDescription = label },
        )
        DropdownMenu(
            expanded = open,
            onDismissRequest = { open = false },
            containerColor = WhelkTheme.colors.surface,
        ) {
            if (!answer.isNullOrEmpty()) {
                DropdownMenuItem(
                    text = { OptionLabel(stringResource(R.string.answer_copy)) },
                    onClick = {
                        open = false
                        clipboard.setText(AnnotatedString(answer))
                    },
                )
                DropdownMenuItem(
                    text = { OptionLabel(stringResource(R.string.answer_share)) },
                    onClick = {
                        open = false
                        val send = Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, answer)
                        context.startActivity(Intent.createChooser(send, null))
                    },
                )
            }
            if (onFork != null) {
                DropdownMenuItem(
                    text = { OptionLabel(stringResource(R.string.fork_from_here)) },
                    onClick = {
                        open = false
                        onFork()
                    },
                )
            }
            if (onJudge != null) {
                DropdownMenuItem(
                    text = { OptionLabel(stringResource(R.string.judge_good)) },
                    onClick = {
                        open = false
                        onJudge(VerdictKind.ACCEPT)
                    },
                )
                DropdownMenuItem(
                    text = { OptionLabel(stringResource(R.string.judge_bad)) },
                    onClick = {
                        open = false
                        onJudge(VerdictKind.REJECT)
                    },
                )
                DropdownMenuItem(
                    text = { OptionLabel(stringResource(R.string.judge_correct)) },
                    onClick = {
                        open = false
                        onJudge(VerdictKind.CORRECTED)
                    },
                )
            }
        }
    }
}

@Composable
private fun OptionLabel(text: String) {
    Text(
        text = text,
        style = WhelkTheme.type.ui(15),
        color = WhelkTheme.colors.foreground,
    )
}

@Composable
private fun ReasoningBlock(
    text: String,
    isActive: Boolean,
) {
    var expanded by remember { mutableStateOf(isActive) }
    var userChose by remember { mutableStateOf(false) }
    LaunchedEffect(isActive) {
        if (!userChose) expanded = isActive
    }

    Column(
        Modifier
            .fillMaxWidth()
            .padding(vertical = WhelkSpacing.tight)
            .background(WhelkTheme.colors.surface, RectangleShape)
            .border(WhelkSpacing.hairline, WhelkTheme.colors.hairlineEmphasis, RectangleShape)
            .clickable(role = SemanticsRole.Button) {
                userChose = true
                expanded = !expanded
            }.padding(WhelkSpacing.medium),
    ) {
        ReasoningLabel(isActive = isActive, expanded = expanded)
        if (expanded) {
            MarkdownText(text, Modifier.padding(top = WhelkSpacing.small))
        }
    }
}

@Composable
private fun ReasoningLabel(
    isActive: Boolean,
    expanded: Boolean,
) {
    val label = if (isActive) "thinking" else "reasoning"
    val spoken =
        stringResource(
            when {
                isActive -> R.string.a11y_thinking
                expanded -> R.string.a11y_reasoning_expanded
                else -> R.string.a11y_reasoning_collapsed
            },
        )
    val described = Modifier.semantics { contentDescription = spoken }
    if (isActive) {
        LedgerLabel(label, described.alpha(pulse()))
    } else {
        LedgerLabel(label, described)
    }
}

@Composable
private fun pulse(): Float {
    val transition = rememberInfiniteTransition(label = "thinking")
    val alpha by transition.animateFloat(
        initialValue = 0.3f,
        targetValue = 1f,
        animationSpec =
            infiniteRepeatable(
                animation = tween(900, easing = LinearEasing),
                repeatMode = RepeatMode.Reverse,
            ),
        label = "thinking-alpha",
    )
    return alpha
}

@Composable
private fun ConnectorBadge(
    connectorId: String,
    tier: String?,
) {
    val spoken = if (tier != null) "$connectorId · $tier" else connectorId
    Row(
        modifier =
            Modifier
                .background(WhelkTheme.colors.surface, RectangleShape)
                .border(WhelkSpacing.hairline, WhelkTheme.colors.hairlineEmphasis, RectangleShape)
                .padding(horizontal = 6.dp, vertical = 2.dp)
                .semantics(mergeDescendants = true) { contentDescription = spoken },
        horizontalArrangement = Arrangement.spacedBy(3.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Icon(
            painter = painterResource(R.drawable.ic_cloud),
            contentDescription = null,
            tint = WhelkTheme.colors.foreground,
            modifier = Modifier.size(12.dp),
        )
        Text(
            text = connectorId,
            style = WhelkTheme.type.ui(11),
            color = WhelkTheme.colors.foreground,
        )
        if (tier != null) {
            Text(
                text = tier,
                style = WhelkTheme.type.ui(11),
                color = WhelkTheme.colors.secondary,
            )
        }
    }
}

@Composable
fun ToolCallCard(
    view: ToolCallView,
    modifier: Modifier = Modifier,
    awaitingPermission: Boolean = false,
    onOpenChild: ((ChildSessionView) -> Unit)? = null,
) {
    var expanded by remember { mutableStateOf(false) }
    Row(
        modifier
            .fillMaxWidth()
            .padding(vertical = WhelkSpacing.tight)
            .height(IntrinsicSize.Min)
            .background(WhelkTheme.colors.surface, RectangleShape)
            .border(WhelkSpacing.hairline, WhelkTheme.colors.hairline, RectangleShape),
    ) {
        Box(
            Modifier
                .width(2.dp)
                .fillMaxHeight()
                .background(toolStatusColor(view.status, awaitingPermission), RectangleShape),
        )
        Column(Modifier.weight(1f)) {
            Row(
                Modifier
                    .fillMaxWidth()
                    .clickable(role = SemanticsRole.Button) { expanded = !expanded }
                    .padding(WhelkSpacing.medium),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.small),
            ) {
                ToolStatusGlyph(view.status, awaitingPermission = awaitingPermission)
                Column(modifier = Modifier.weight(1f)) {
                    Text(
                        text = view.name,
                        style = WhelkTheme.type.data(13),
                        color = WhelkTheme.colors.foreground,
                    )
                    val summary =
                        remember(view.name, view.arguments) {
                            describeToolArgs(view.name, view.arguments).summary
                        }
                    if (summary != null) {
                        Text(
                            text = summary,
                            style = WhelkTheme.type.data(12),
                            color = WhelkTheme.colors.secondary,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                }
                view.source?.let { source ->
                    if (source.badged) {
                        val tierLabel =
                            when (source.tier) {
                                "unsigned" -> stringResource(R.string.connector_tier_unsigned)
                                "community" -> stringResource(R.string.connector_tier_community)
                                "verified" -> stringResource(R.string.connector_tier_verified)
                                else -> null
                            }
                        ConnectorBadge(connectorId = source.connectorId, tier = tierLabel)
                    }
                }
            }

            if (view.liveOutput.isNotEmpty()) {
                HairlineDivider()
                LiveOutput(view.liveOutput)
            }
            if (view.children.isNotEmpty()) {
                HairlineDivider()
                ChildSessionList(view.children, onOpenChild)
            }
            val (openParts, foldedParts) = remember(view.parts) { splitToolParts(view.parts) }
            openParts.forEach { ToolResultPartView(it) }

            val answer = remember(view.name, view.result) { view.result?.let { brainAnswer(view.name, it) } }
            if (answer != null) {
                HairlineDivider()
                BrainFacts(
                    answer.facts,
                    entities = answer.entities,
                    abstained = answer.abstained,
                    reason = answer.reason,
                )
            } else if (expanded) {
                HairlineDivider()
                if (view.arguments.isNotEmpty()) {
                    Text(
                        text = view.arguments,
                        style = WhelkTheme.type.data(12),
                        color = WhelkTheme.colors.secondary,
                        modifier =
                            Modifier
                                .horizontalScroll(rememberScrollState())
                                .padding(WhelkSpacing.medium),
                    )
                }
                if (view.parts.isNotEmpty()) {
                    foldedParts.forEach { ToolResultPartView(it) }
                } else {
                    view.result?.let { result ->
                        Text(
                            text = result,
                            style = WhelkTheme.type.data(12),
                            color = WhelkTheme.colors.foreground,
                            modifier =
                                Modifier
                                    .horizontalScroll(rememberScrollState())
                                    .padding(WhelkSpacing.medium),
                        )
                    }
                }
            }
            view.modelView?.let { modelView ->
                HairlineDivider()
                ModelViewNote(modelView)
            }
        }
    }
}

@Composable
private fun toolStatusColor(
    status: ToolCallStatus?,
    awaitingPermission: Boolean,
): Color =
    if (awaitingPermission) {
        WhelkTheme.colors.accent
    } else {
        when (status) {
            ToolCallStatus.COMPLETED -> WhelkTheme.colors.success
            ToolCallStatus.FAILED -> WhelkTheme.colors.failure
            ToolCallStatus.CANCELLED -> WhelkTheme.colors.secondary
            ToolCallStatus.UNKNOWN, null -> WhelkTheme.colors.inFlight
        }
    }

@Composable
private fun ModelViewNote(modelView: ModelView) {
    Column(
        Modifier.padding(WhelkSpacing.medium),
        verticalArrangement = Arrangement.spacedBy(WhelkSpacing.tight),
    ) {
        modelView.modelViewLines().forEach { line ->
            val caption =
                when (line) {
                    is ModelViewLine.Fields -> R.string.tool_model_saw_fields
                    is ModelViewLine.File -> R.string.tool_model_saw_file
                    is ModelViewLine.Redactions -> R.string.tool_model_saw_redacted
                }
            Text(
                text = stringResource(caption),
                style = WhelkTheme.type.ui(12),
                color = WhelkTheme.colors.foreground,
            )
            Text(
                text = line.value,
                style = WhelkTheme.type.data(12),
                color = WhelkTheme.colors.secondary,
            )
        }
    }
}

@Composable
private fun ToolStatusGlyph(
    status: ToolCallStatus?,
    awaitingPermission: Boolean = false,
) {
    val color = toolStatusColor(status, awaitingPermission)
    val (glyph, spoken) =
        if (awaitingPermission) {
            "✋" to R.string.tool_waiting_permission
        } else {
            when (status) {
                ToolCallStatus.COMPLETED -> "✓" to R.string.a11y_tool_completed
                ToolCallStatus.FAILED -> "✕" to R.string.a11y_tool_failed
                ToolCallStatus.CANCELLED -> "–" to R.string.a11y_tool_cancelled
                ToolCallStatus.UNKNOWN, null -> "…" to R.string.a11y_tool_running
            }
        }
    val description = stringResource(spoken)
    Text(
        text = glyph,
        style = WhelkTheme.type.ui(13),
        color = color,
        modifier = Modifier.semantics { contentDescription = description },
    )
}

fun splitToolParts(parts: List<ToolResultPart>): Pair<List<ToolResultPart>, List<ToolResultPart>> =
    parts.partition { it is ToolResultPart.Diff }

@Composable
private fun LiveOutput(output: String) {
    val shown = remember(output) { liveOutputTail(output, liveOutputShownLines()) }
    Text(
        text = shown,
        style = WhelkTheme.type.data(12),
        color = WhelkTheme.colors.secondary,
        modifier =
            Modifier
                .horizontalScroll(rememberScrollState())
                .padding(WhelkSpacing.medium),
    )
}

@Composable
private fun ChildSessionList(
    children: List<ChildSessionView>,
    onOpen: ((ChildSessionView) -> Unit)?,
) {
    Column(Modifier.fillMaxWidth().padding(WhelkSpacing.medium)) {
        Text(
            text = stringResource(R.string.child_sessions_label).uppercase(),
            style = WhelkTheme.type.data(10).copy(letterSpacing = 1.4.sp),
            color = WhelkTheme.colors.secondary,
        )
        children.forEach { child -> ChildSessionRow(child, onOpen) }
    }
}

@Composable
private fun ChildSessionRow(
    child: ChildSessionView,
    onOpen: ((ChildSessionView) -> Unit)?,
) {
    val openLabel = stringResource(R.string.a11y_child_session_open)
    Row(
        Modifier
            .fillMaxWidth()
            .then(
                if (onOpen != null) {
                    Modifier.clickable(onClickLabel = openLabel, role = SemanticsRole.Button) { onOpen(child) }
                } else {
                    Modifier
                },
            ).padding(vertical = WhelkSpacing.small),
        verticalAlignment = Alignment.Top,
        horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.small),
    ) {
        ChildStatusGlyph(child)
        Column(Modifier.weight(1f)) {
            Text(
                text = child.prompt,
                style = WhelkTheme.type.ui(14),
                color = WhelkTheme.colors.foreground,
                maxLines = 2,
                overflow = TextOverflow.Ellipsis,
            )
            child.answer?.takeIf { it.isNotBlank() }?.let { answer ->
                Text(
                    text = answer,
                    style = WhelkTheme.type.ui(13),
                    color = WhelkTheme.colors.foreground,
                    maxLines = 3,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
        Text(
            text = childStatusWord(child),
            style = WhelkTheme.type.ui(12),
            color = if (isWaiting(child)) WhelkTheme.colors.accent else WhelkTheme.colors.secondary,
        )
    }
}

private fun isWaiting(child: ChildSessionView): Boolean = child.status == null && child.waiting

@Composable
private fun childStatusWord(child: ChildSessionView): String {
    val resId =
        when {
            isWaiting(child) -> R.string.conversation_status_waiting
            child.status == null -> R.string.conversation_status_working
            child.status == ToolCallStatus.COMPLETED -> R.string.child_status_done
            child.status == ToolCallStatus.FAILED -> R.string.child_status_failed
            child.status == ToolCallStatus.CANCELLED -> R.string.child_status_cancelled
            else -> R.string.child_status_stopped
        }
    return stringResource(resId)
}

@Composable
private fun ChildStatusGlyph(child: ChildSessionView) {
    if (isWaiting(child)) {
        val description = stringResource(R.string.conversation_status_waiting)
        Text(
            text = "⏳",
            style = WhelkTheme.type.ui(13),
            color = WhelkTheme.colors.accent,
            modifier = Modifier.semantics { contentDescription = description },
        )
        return
    }
    ToolStatusGlyph(child.status)
}

@Composable
private fun ToolResultPartView(part: ToolResultPart) {
    when (part) {
        is ToolResultPart.Text ->
            Text(
                text = part.text,
                style = WhelkTheme.type.ui(15),
                color = WhelkTheme.colors.foreground,
                modifier = Modifier.padding(WhelkSpacing.medium),
            )

        is ToolResultPart.Diff ->
            Column(Modifier.padding(WhelkSpacing.medium)) {
                LedgerLabel(part.path)
                PatchText(part.diff)
            }

        is ToolResultPart.Terminal ->
            Column(Modifier.padding(WhelkSpacing.medium)) {
                part.command?.let { LedgerLabel(it) }
                Text(
                    text = part.output,
                    style = WhelkTheme.type.data(12),
                    color = WhelkTheme.colors.foreground,
                    modifier =
                        Modifier
                            .horizontalScroll(rememberScrollState())
                            .padding(top = WhelkSpacing.small),
                )
                part.exitCode?.takeIf { it != 0 }?.let {
                    Text(
                        text = stringResource(R.string.tool_exit_code, it),
                        style = WhelkTheme.type.data(11),
                        color = WhelkTheme.colors.failure,
                    )
                }
            }

        is ToolResultPart.Image -> ToolResultImage(part)
    }
}

@Composable
private fun ToolResultImage(part: ToolResultPart.Image) {
    val bitmap by produceState<ImageBitmap?>(null, part.data) {
        value =
            withContext(Dispatchers.Default) {
                runCatching {
                    val bytes = android.util.Base64.decode(part.data, android.util.Base64.DEFAULT)
                    decodeThumbnail(bytes)?.asImageBitmap()
                }.getOrNull()
            }
    }

    val shown = bitmap
    if (shown != null) {
        Image(
            bitmap = shown,
            contentDescription = stringResource(R.string.tool_result_image, part.mediaType),
            modifier =
                Modifier
                    .padding(WhelkSpacing.medium)
                    .fillMaxWidth()
                    .heightIn(max = 280.dp)
                    .background(WhelkTheme.colors.surface)
                    .border(WhelkSpacing.hairline, WhelkTheme.colors.hairlineEmphasis, RectangleShape),
            contentScale = ContentScale.Fit,
            alignment = Alignment.CenterStart,
        )
    } else {
        Text(
            text = stringResource(R.string.tool_result_image_undecodable, part.mediaType),
            style = WhelkTheme.type.data(12),
            color = WhelkTheme.colors.secondary,
            modifier = Modifier.padding(WhelkSpacing.medium),
        )
    }
}

@Composable
fun PermissionCard(
    request: PermissionRequest,
    onDecide: (PermissionOption) -> Unit,
    modifier: Modifier = Modifier,
    host: String? = null,
    answering: Boolean = false,
    committedOption: PermissionOption? = null,
    readOnly: Boolean = false,
) {
    Row(
        modifier
            .fillMaxWidth()
            .height(IntrinsicSize.Min)
            .background(WhelkTheme.colors.surface, RectangleShape)
            .border(WhelkSpacing.hairline, WhelkTheme.colors.hairline, RectangleShape),
    ) {
        Box(Modifier.width(2.dp).fillMaxHeight().background(WhelkTheme.colors.accent, RectangleShape))
        Column(
            Modifier.weight(1f).padding(WhelkSpacing.large),
            verticalArrangement = Arrangement.spacedBy(WhelkSpacing.small),
        ) {
            LedgerLabel(stringResource(R.string.permission_label))
            Text(
                text = request.title,
                style = WhelkTheme.type.ui(17),
                color = WhelkTheme.colors.foreground,
                modifier = Modifier.semantics { liveRegion = LiveRegionMode.Polite },
            )
            val badge =
                when (request.reversibility) {
                    ActionReversibility.READ -> stringResource(R.string.reversibility_read)
                    ActionReversibility.REVERSIBLE_CONTAINED -> stringResource(R.string.reversibility_reversible)
                    ActionReversibility.REVERSIBLE_WIDE -> stringResource(R.string.reversibility_wide)
                    ActionReversibility.HARD_TO_REVERSE -> stringResource(R.string.reversibility_hard)
                    ActionReversibility.NEVER -> stringResource(R.string.reversibility_never)
                    ActionReversibility.UNKNOWN, null -> null
                }
            badge?.let {
                Text(
                    text = it,
                    style = WhelkTheme.type.ui(13),
                    color = WhelkTheme.colors.foreground,
                )
            }
            request.anchor?.let { anchor ->
                Column(
                    Modifier
                        .fillMaxWidth()
                        .background(WhelkTheme.colors.background, RectangleShape)
                        .border(WhelkSpacing.hairline, WhelkTheme.colors.hairline, RectangleShape)
                        .padding(WhelkSpacing.small),
                    verticalArrangement = Arrangement.spacedBy(WhelkSpacing.tight),
                ) {
                    Text(
                        text = anchor.summary,
                        style = WhelkTheme.type.ui(14),
                        color = WhelkTheme.colors.foreground,
                    )
                    anchor.fields.orEmpty().forEach { field ->
                        Text(
                            text = "${field.label}: ${field.value}",
                            style = WhelkTheme.type.data(12),
                            color = WhelkTheme.colors.secondary,
                        )
                    }
                    anchor.body?.takeIf { it.isNotEmpty() }?.let { body ->
                        Text(
                            text = body,
                            style = WhelkTheme.type.data(12),
                            color = WhelkTheme.colors.secondary,
                        )
                    }
                }
            }
            request.detail?.let { detail ->
                if (looksLikeDiff(detail)) {
                    PatchPreview(detail)
                } else {
                    Text(
                        text = detail,
                        style = WhelkTheme.type.ui(15),
                        color = WhelkTheme.colors.foreground,
                    )
                }
            }
            request.workingDirectory?.let {
                Text(text = it, style = WhelkTheme.type.data(12), color = WhelkTheme.colors.secondary)
            }
            host?.takeIf { it.isNotBlank() }?.let {
                Text(
                    text = stringResource(R.string.permission_on_host, it),
                    style = WhelkTheme.type.data(12),
                    color = WhelkTheme.colors.secondary,
                )
            }
            request.alwaysScope?.takeIf { it.isNotEmpty() }?.let { scope ->
                Text(
                    text = stringResource(R.string.permission_always_scope, scope.joinToString(", ")),
                    style = WhelkTheme.type.ui(13),
                    color = WhelkTheme.colors.foreground,
                )
            }
            if (committedOption != null) {
                val denied = committedOption.kind == PermissionOptionKind.DENY
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.small),
                ) {
                    Text(
                        text = if (denied) "✕" else "✓",
                        style = WhelkTheme.type.ui(15),
                        color = if (denied) WhelkTheme.colors.failure else WhelkTheme.colors.success,
                    )
                    Text(
                        text = committedOption.label,
                        style = WhelkTheme.type.ui(13),
                        color = WhelkTheme.colors.foreground,
                        modifier = Modifier.semantics { liveRegion = LiveRegionMode.Polite },
                    )
                    CircularProgressIndicator(
                        modifier = Modifier.size(WhelkSpacing.large),
                        strokeWidth = WhelkSpacing.hairline,
                        color = WhelkTheme.colors.secondary,
                    )
                }
            } else if (!readOnly) {
                val primaryId = request.options.firstOrNull { it.kind == PermissionOptionKind.ALLOW }?.id
                Column(
                    verticalArrangement = Arrangement.spacedBy(WhelkSpacing.small),
                ) {
                    request.options.forEach { option ->
                        OutlineButton(
                            label = option.label,
                            onClick = { onDecide(option) },
                            enabled = !answering,
                            destructive = option.kind == PermissionOptionKind.DENY,
                            preferred = option.id == primaryId,
                            modifier = Modifier.fillMaxWidth(),
                        )
                    }
                }
                if (answering) {
                    Text(
                        text = stringResource(R.string.permission_sending),
                        style = WhelkTheme.type.ui(13),
                        color = WhelkTheme.colors.secondary,
                    )
                }
            }
        }
    }
}

@Composable
fun ErrorNotice(
    error: SessionError,
    modifier: Modifier = Modifier,
    onRetry: (() -> Unit)? = null,
    offer: RouteOffer? = null,
    onEnableConnector: ((String) -> Unit)? = null,
) {
    val offConnector =
        error.takeIf { it.messageKey == ErrorReason.CONNECTOR_OFF }?.messageArgs?.get("connector")
    val offConnectorName = error.messageArgs?.get("name")
    val context = LocalContext.current
    NoticeCard(WhelkTheme.colors.failure, modifier) {
        Text(
            text = error.displayMessage(context.resources),
            style = WhelkTheme.type.ui(15),
            color = WhelkTheme.colors.foreground,
        )
        if (onRetry != null && offConnector == null) {
            OutlineButton(stringResource(R.string.turn_retry), onRetry)
        }
        if (offConnector != null && offConnectorName != null && onEnableConnector != null) {
            ErrorAction(stringResource(R.string.turn_enable_connector, offConnectorName)) {
                onEnableConnector(offConnector)
            }
        }
        if (onRetry != null && offer != null) {
            FlowRow(
                horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.medium),
                verticalArrangement = Arrangement.spacedBy(WhelkSpacing.tight),
            ) {
                offer.retryAt?.let { at ->
                    val time = DateUtils.formatDateTime(context, at * 1000, DateUtils.FORMAT_SHOW_TIME)
                    if (offer.scheduled) {
                        Text(
                            stringResource(R.string.turn_retries_at, time),
                            style = WhelkTheme.type.ui(15),
                            color = WhelkTheme.colors.secondary,
                            modifier = Modifier.padding(vertical = WhelkSpacing.small),
                        )
                    } else {
                        ErrorAction(stringResource(R.string.turn_retry_at, time)) { offer.onRetryLater(at) }
                    }
                }
                offer.continueOn?.let { name ->
                    val label =
                        if (offer.continueIsCloud) {
                            stringResource(R.string.turn_continue_on_cloud, name)
                        } else {
                            stringResource(R.string.turn_continue_on, name)
                        }
                    ErrorAction(label, offer.onContinue)
                }
            }
        }
    }
}

@Composable
fun CancelledTurnNotice(
    onRetry: () -> Unit,
    modifier: Modifier = Modifier,
) {
    NoticeCard(WhelkTheme.colors.secondary, modifier) {
        Text(
            text = stringResource(R.string.turn_cancelled),
            style = WhelkTheme.type.ui(15),
            color = WhelkTheme.colors.foreground,
        )
        OutlineButton(stringResource(R.string.turn_retry), onRetry)
    }
}

@Composable
private fun NoticeCard(
    rule: Color,
    modifier: Modifier = Modifier,
    content: @Composable ColumnScope.() -> Unit,
) {
    Row(
        modifier
            .fillMaxWidth()
            .padding(vertical = WhelkSpacing.small)
            .height(IntrinsicSize.Min)
            .background(WhelkTheme.colors.surface, RectangleShape)
            .border(WhelkSpacing.hairline, WhelkTheme.colors.hairline, RectangleShape),
    ) {
        Box(Modifier.width(2.dp).fillMaxHeight().background(rule, RectangleShape))
        Column(
            Modifier.weight(1f).padding(WhelkSpacing.medium),
            verticalArrangement = Arrangement.spacedBy(WhelkSpacing.small),
            content = content,
        )
    }
}

data class RouteOffer(
    val retryAt: Long?,
    val scheduled: Boolean,
    val continueOn: String?,
    val continueIsCloud: Boolean,
    val onRetryLater: (Long) -> Unit,
    val onContinue: () -> Unit,
)

@Composable
private fun ErrorAction(
    label: String,
    onClick: () -> Unit,
) {
    Text(
        text = label,
        style = WhelkTheme.type.ui(15),
        color = WhelkTheme.colors.accent,
        modifier =
            Modifier
                .minimumInteractiveComponentSize()
                .clickable(onClick = onClick, role = SemanticsRole.Button),
    )
}

@Composable
private fun StreamingIndicator() {
    val transition = rememberInfiniteTransition(label = "streaming")
    val phase by transition.animateFloat(
        initialValue = 0f,
        targetValue = 1f,
        animationSpec = infiniteRepeatable(tween(WORKING_CYCLE_MS, easing = LinearEasing)),
        label = "streaming-phase",
    )
    Row(
        Modifier.heightIn(min = 24.dp),
        horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.small),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(
            text = stringResource(R.string.message_answering),
            style = WhelkTheme.type.label(),
            color = WhelkTheme.colors.secondary,
        )
        Row(horizontalArrangement = Arrangement.spacedBy(3.dp)) {
            repeat(WORKING_DOTS) { index ->
                Box(
                    Modifier
                        .size(4.dp)
                        .graphicsLayer { alpha = dotAlpha(phase, index) }
                        .background(WhelkTheme.colors.secondary, CircleShape),
                )
            }
        }
    }
}

private const val WORKING_CYCLE_MS = 1_400
private const val WORKING_DOTS = 3

private fun dotAlpha(
    phase: Float,
    index: Int,
): Float {
    val shifted = (phase - index.toFloat() / (WORKING_DOTS + 1) + 1f) % 1f
    val wave = 1f - kotlin.math.abs(shifted * 2f - 1f)
    return 0.25f + 0.75f * wave
}

@Composable
private fun StreamingCaret() {
    val transition = rememberInfiniteTransition(label = "caret")
    val blink by transition.animateFloat(
        initialValue = 1f,
        targetValue = 1f,
        animationSpec =
            infiniteRepeatable(
                keyframes {
                    durationMillis = CARET_CYCLE_MS
                    1f at 0
                    1f at 450
                    0f at 550
                    0f at 950
                },
            ),
        label = "caret-blink",
    )
    Box(
        Modifier
            .padding(top = WhelkSpacing.tight)
            .size(width = 2.dp, height = 16.dp)
            .graphicsLayer { alpha = blink }
            .background(WhelkTheme.colors.foreground, RectangleShape)
            .clearAndSetSemantics { },
    )
}

private const val CARET_CYCLE_MS = 1_000

@Composable
fun BoundaryDivider(
    armed: Boolean,
    harness: String?,
    host: String? = null,
    workspace: String? = null,
    modifier: Modifier = Modifier,
) {
    Row(
        modifier.fillMaxWidth().padding(vertical = WhelkSpacing.large),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.medium),
    ) {
        Box(
            Modifier
                .weight(1f)
                .background(WhelkTheme.colors.hairline)
                .padding(top = WhelkSpacing.hairline),
        ) { HairlineDivider() }
        Text(
            text =
                if (armed) {
                    val summary =
                        listOfNotNull(
                            hostComponent(host),
                            harnessDisplayName(harness),
                            workspace?.takeIf { it.isNotEmpty() },
                        ).joinToString(" · ")
                    buildAnnotatedString {
                        withStyle(SpanStyle(color = WhelkTheme.colors.work)) {
                            append(if (summary.isEmpty()) "Using" else "Using $summary")
                        }
                    }
                } else {
                    AnnotatedString("Continued as chat")
                },
            style = WhelkTheme.type.label(),
            color = WhelkTheme.colors.secondary,
            textAlign = TextAlign.Center,
        )
        Box(Modifier.weight(1f)) { HairlineDivider() }
    }
}
