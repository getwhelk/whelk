package app.whelk.core.event

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Test

class TurnProgressTest {
    private fun assistant(
        started: Long?,
        firstDelta: Long? = null,
        ended: Long? = null,
        outputTokens: UInt? = null,
        completionTokens: Long? = null,
        stopReason: StopReason? = null,
    ) = TranscriptMessage(
        id = "a1",
        role = Role.ASSISTANT,
        stopReason = stopReason,
        usage = completionTokens?.let { TokenUsage(completionTokens = it) },
        startedAtMs = started,
        firstDeltaAtMs = firstDelta,
        endedAtMs = ended,
        outputTokens = outputTokens,
    )

    @Test
    fun `before the first token the label is the elapsed time`() {
        val message = assistant(started = 1_000)
        assertEquals("2.0s", message.progressLabel(3_000))
        assertFalse(message.turnProgress(3_000)!!.finished)
    }

    @Test
    fun `while generating the label shows the live count and rate`() {
        val message = assistant(started = 1_000, firstDelta = 1_200, outputTokens = 10u)
        assertEquals("10 tok · 5 tok/s", message.progressLabel(3_200))
    }

    @Test
    fun `on completion the final usage and the generation window set the rate`() {
        val message =
            assistant(
                started = 1_000,
                firstDelta = 1_200,
                ended = 2_200,
                outputTokens = 10u,
                completionTokens = 20,
                stopReason = StopReason.NATURAL,
            )
        assertEquals("20 tok · 20 tok/s", message.progressLabel(9_999))
    }

    @Test
    fun `a stopped turn reads as stopped, never as nothing`() {
        val message =
            assistant(
                started = 1_000,
                firstDelta = 1_200,
                ended = 2_200,
                outputTokens = 10u,
                stopReason = StopReason.CANCELLED,
            )
        assertEquals("Stopped", message.progressLabel(9_999))
    }

    @Test
    fun `a user message has no progress`() {
        val message = TranscriptMessage(id = "u1", role = Role.USER, startedAtMs = 1)
        assertNull(message.turnProgress(2))
    }
}
