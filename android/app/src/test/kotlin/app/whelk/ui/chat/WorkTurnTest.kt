package app.whelk.ui.chat

import app.whelk.core.event.Role
import app.whelk.core.event.Segment
import app.whelk.core.event.StopReason
import app.whelk.core.event.ToolCallStatus
import app.whelk.core.event.ToolCallView
import app.whelk.core.event.TranscriptMessage
import app.whelk.core.event.TranscriptState
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import uniffi.whelk_core.TurnPhase

class WorkTurnTest {
    private fun tool(status: ToolCallStatus?) = Segment.Tool(ToolCallView(id = "t", name = "bash", status = status))

    private val transcript =
        TranscriptState(
            messages =
                listOf(
                    TranscriptMessage(id = "u1", role = Role.USER, segments = listOf(Segment.Text("Fix it."))),
                    TranscriptMessage(
                        id = "a1",
                        role = Role.ASSISTANT,
                        segments = listOf(Segment.Text("Looking."), tool(ToolCallStatus.COMPLETED)),
                        stopReason = StopReason.TOOL_USE,
                    ),
                    TranscriptMessage(
                        id = "a2",
                        role = Role.ASSISTANT,
                        segments = listOf(tool(ToolCallStatus.FAILED), Segment.Text("Fixed.")),
                        stopReason = StopReason.NATURAL,
                    ),
                ),
        )

    @Test
    fun theCoreFoldsTheTurnThisClientShapes() {
        val folds = workTurnFolds(transcript)
        val turn = folds[1].turn!!
        assertEquals(TurnPhase.DONE, turn.phase)
        assertEquals(2u, turn.tools)
        assertEquals(1u, turn.failed)
        assertNull(folds[0].turn)
        assertEquals(listOf(1u), folds[2].answerSteps)
        assertEquals(turn, turnHolding(folds, 2))
        assertEquals("Fixed.", answerOf(turn, folds, transcript.messages))
    }

    @Test
    fun aMessageNewerThanTheFoldsHoldsNoTurn() {
        assertNull(turnHolding(emptyList(), 0))
        assertNull(turnHolding(workTurnFolds(transcript), 3))
    }

    private val pendingTranscript =
        listOf(
            TranscriptMessage(id = "u1", role = Role.USER, segments = listOf(Segment.Text("Do it."))),
            TranscriptMessage(
                id = "a1",
                role = Role.ASSISTANT,
                segments =
                    listOf(
                        Segment.Text("Running."),
                        Segment.Tool(ToolCallView(id = "call-7", name = "bash")),
                    ),
            ),
        )

    @Test
    fun thePendingCallResolvesToTheMessageThatHoldsIt() {
        assertEquals("a1", pendingPermissionMessageId(pendingTranscript, "call-7"))
    }

    @Test
    fun aMissingCallIdResolvesToNoMessage() {
        assertNull(pendingPermissionMessageId(pendingTranscript, "call-404"))
        assertNull(pendingPermissionMessageId(pendingTranscript, null))
    }
}
