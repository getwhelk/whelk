package app.whelk.ui.chat

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.RectangleShape
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import app.whelk.R
import app.whelk.core.event.Segment
import app.whelk.core.event.StopReason
import app.whelk.core.event.ToolCallStatus
import app.whelk.core.event.ToolCallView
import app.whelk.core.event.TranscriptMessage
import app.whelk.core.event.TranscriptState
import app.whelk.ui.theme.WhelkSpacing
import app.whelk.ui.theme.WhelkTheme
import uniffi.whelk_core.MessageFold
import uniffi.whelk_core.MessageShape
import uniffi.whelk_core.StepShape
import uniffi.whelk_core.TurnPhase
import uniffi.whelk_core.WorkTurn
import uniffi.whelk_core.foldWorkTurns

fun workTurnFolds(transcript: TranscriptState): List<MessageFold> =
    foldWorkTurns(
        transcript.messages.map { it.shape() },
        transcript.turnRunning,
        transcript.pendingPermission != null,
    )

fun TranscriptMessage.shape(): MessageShape =
    MessageShape(
        assistant = role == app.whelk.core.event.Role.ASSISTANT,
        streaming = isStreaming,
        stopped = error != null || stopReason == StopReason.CANCELLED,
        steps =
            segments.map {
                when (it) {
                    is Segment.Text -> StepShape.Text
                    is Segment.Reasoning -> StepShape.Reasoning
                    is Segment.Tool -> StepShape.Tool(it.view.status != null, it.view.status == ToolCallStatus.FAILED)
                }
            },
    )

fun pendingPermissionMessageId(
    messages: List<TranscriptMessage>,
    toolCallId: String?,
): String? {
    if (toolCallId == null) return null
    return messages
        .firstOrNull { message ->
            message.segments.any { it is Segment.Tool && it.view.id == toolCallId }
        }?.id
}

fun turnHolding(
    folds: List<MessageFold>,
    index: Int,
): WorkTurn? =
    if (folds.getOrNull(index)?.folded == true) {
        folds.subList(0, index + 1).lastOrNull { it.turn != null }?.turn
    } else {
        null
    }

fun answerOf(
    turn: WorkTurn,
    folds: List<MessageFold>,
    messages: List<TranscriptMessage>,
): String =
    (turn.firstMessage.toInt()..turn.lastMessage.toInt()).joinToString("") { index ->
        folds[index].answerSteps.joinToString("") { step ->
            (messages[index].segments[step.toInt()] as? Segment.Text)?.text.orEmpty()
        }
    }

@Composable
fun WorkTurnSummary(
    turn: WorkTurn,
    messages: List<TranscriptMessage>,
    approvalInHeader: Boolean,
    approval: @Composable () -> Unit,
) {
    Column(Modifier.fillMaxWidth().padding(vertical = WhelkSpacing.tight)) {
        if (turn.phase == TurnPhase.AWAITING_APPROVAL && approvalInHeader) approval()
        Row(
            Modifier
                .fillMaxWidth()
                .height(IntrinsicSize.Min)
                .background(WhelkTheme.colors.surface, RectangleShape)
                .border(WhelkSpacing.hairline, WhelkTheme.colors.hairlineEmphasis, RectangleShape)
                .testTag("work-turn-summary"),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Box(Modifier.width(2.dp).fillMaxHeight().background(WhelkTheme.colors.work))
            Column(Modifier.weight(1f).padding(WhelkSpacing.medium)) {
                Row(horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.small)) {
                    liveTool(turn, messages)?.let {
                        Text(
                            text = it.name,
                            style = WhelkTheme.type.data(12),
                            color = WhelkTheme.colors.foreground,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                    Text(
                        text = stringResource(phaseLabel(turn.phase)),
                        style = WhelkTheme.type.ui(15),
                        color = WhelkTheme.colors.foreground,
                    )
                }
                Row(horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.small)) {
                    Text(
                        text = stringResource(R.string.work_turn_tools, turn.tools.toInt()),
                        style = WhelkTheme.type.data(11),
                        color = WhelkTheme.colors.secondary,
                    )
                    if (turn.failed > 0u) {
                        Text(
                            text = stringResource(R.string.work_turn_failed, turn.failed.toInt()),
                            style = WhelkTheme.type.data(11),
                            color = WhelkTheme.colors.failure,
                        )
                    }
                }
            }
        }
    }
}

private fun phaseLabel(phase: TurnPhase): Int =
    when (phase) {
        TurnPhase.WORKING -> R.string.conversation_status_working
        TurnPhase.RUNNING_TOOL -> R.string.a11y_tool_running
        TurnPhase.AWAITING_APPROVAL -> R.string.conversation_status_waiting
        TurnPhase.DONE -> R.string.a11y_tool_completed
        TurnPhase.STOPPED -> R.string.work_turn_stopped
    }

private fun liveTool(
    turn: WorkTurn,
    messages: List<TranscriptMessage>,
): ToolCallView? {
    val step = turn.liveTool ?: return null
    return (messages.getOrNull(step.message.toInt())?.segments?.getOrNull(step.step.toInt()) as? Segment.Tool)?.view
}
