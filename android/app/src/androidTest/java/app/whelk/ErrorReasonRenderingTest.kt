package app.whelk

import androidx.test.platform.app.InstrumentationRegistry
import app.whelk.core.event.ErrorCode
import app.whelk.core.event.ErrorReason
import app.whelk.core.event.SessionError
import app.whelk.ui.chat.displayMessage
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class ErrorReasonRenderingTest {
    private val resources = InstrumentationRegistry.getInstrumentation().targetContext.resources

    private fun argumentsFor(reason: ErrorReason): Map<String, String> =
        when (reason) {
            ErrorReason.SERVER_ERROR_STATUS -> mapOf("status" to "503")
            ErrorReason.FRAME_TOO_LARGE -> mapOf("megabytes" to "8")
            ErrorReason.AGENT_REFUSED,
            ErrorReason.AGENT_UNKNOWN_HOST,
            ErrorReason.AGENT_NO_NETWORK,
            ErrorReason.PROTOCOL_HUB_UNKNOWN_VERSION,
            -> mapOf("address" to "hub.local:41235")
            ErrorReason.AGENT_TIMED_OUT ->
                mapOf("address" to "hub.local:41235", "seconds" to "10")
            ErrorReason.PROTOCOL_HUB_BEHIND,
            ErrorReason.PROTOCOL_CLIENT_BEHIND,
            -> mapOf("address" to "hub.local:41235", "hub" to "1", "client" to "2")
            ErrorReason.RATE_LIMITED_UNTIL -> mapOf("resets_at" to "1700000000")
            ErrorReason.SERVER_SAID ->
                mapOf("said" to "workspace is not a directory on this machine.")
            ErrorReason.ARMED_TAIL_STOPPED -> mapOf("reason" to "hub_unreachable")
            ErrorReason.UPSTREAM_RETRYING -> mapOf("seconds" to "2", "attempt" to "3", "attempts" to "4")
            else -> emptyMap()
        }

    @Test
    fun everyReasonRendersItsOwnSentence() {
        val writersCopy = "Der Server hat einen Fehler gemeldet."
        for (reason in ErrorReason.entries) {
            if (reason == ErrorReason.UNKNOWN) continue
            val error =
                SessionError(
                    code = ErrorCode.SERVER,
                    message = writersCopy,
                    messageKey = reason,
                    messageArgs = argumentsFor(reason),
                )
            val rendered = error.displayMessage(resources)
            assertNotEquals(
                "${reason.wire} fell back to the writer's stored sentence",
                writersCopy,
                rendered,
            )
            assertTrue("${reason.wire} rendered nothing", rendered.isNotBlank())
            assertTrue(
                "${reason.wire} left a placeholder in the sentence: $rendered",
                !rendered.contains("%"),
            )
        }
    }

    @Test
    fun theHubThatAnsweredWithoutASessionRendersHere() {
        val error =
            SessionError(
                code = ErrorCode.SERVER,
                message = "eine Nachricht vom schreibenden Gerät",
                messageKey = ErrorReason.AGENT_ANSWERED_WITHOUT_SESSION,
            )
        val rendered = error.displayMessage(resources)
        assertEquals(resources.getString(app.whelk.core.R.string.agent_arm_failed), rendered)
        assertTrue("should say the server answered: $rendered", rendered.contains("answered"))
    }

    @Test
    fun eachArmedTailStopReasonReadsDifferently() {
        val byReason =
            listOf("hub_unreachable", "writes_failing", "undecodable_frame").map { reason ->
                SessionError(
                    code = ErrorCode.SERVER,
                    message = "Der Server hat einen Fehler gemeldet.",
                    messageKey = ErrorReason.ARMED_TAIL_STOPPED,
                    messageArgs = mapOf("reason" to reason),
                ).displayMessage(resources)
            }
        assertEquals("each tail-stop reason renders its own sentence", 3, byReason.toSet().size)
        byReason.forEach {
            assertTrue("a tail-stop reason rendered nothing", it.isNotBlank())
            assertNotEquals(
                "a tail-stop reason fell back to the stored copy",
                "Der Server hat einen Fehler gemeldet.",
                it,
            )
        }
    }
}
