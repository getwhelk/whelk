package app.whelk.core.event

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import java.io.File

class ErrorReasonTest {
    private fun decode(line: String) =
        WhelkJson.decodeFromString(SessionEvent.serializer(), line) as SessionEvent.Failure

    @Test
    fun `a reason and its arguments decode`() {
        val event =
            decode(
                """{"type":"error","code":"decode","message":"m","message_key":"frame_too_large",""" +
                    """"message_args":{"megabytes":"8"}}""",
            )
        assertEquals(ErrorReason.FRAME_TOO_LARGE, event.payload.messageKey)
        assertEquals("8", event.payload.messageArgs?.get("megabytes"))
    }

    @Test
    fun `an unknown reason decodes rather than failing the event`() {
        val event =
            decode(
                """{"type":"error","code":"server","message":"Something the future said.",""" +
                    """"message_key":"a_reason_from_a_newer_build"}""",
            )
        assertEquals(ErrorReason.UNKNOWN, event.payload.messageKey)
        assertEquals("Something the future said.", event.payload.message)
    }

    @Test
    fun `an error without a reason still decodes`() {
        val event = decode("""{"type":"error","code":"network","message":"Can't reach your server."}""")
        assertNull(event.payload.messageKey)
        assertNull(event.payload.messageArgs)
        assertEquals("Can't reach your server.", event.payload.message)
    }

    @Test
    fun `every reason round-trips through its wire name`() {
        for (reason in ErrorReason.entries) {
            val line =
                """{"type":"error","code":"server","message":"m","message_key":"${reason.wire}"}"""
            assertEquals("round-trip failed for ${reason.wire}", reason, decode(line).payload.messageKey)
        }
    }

    @Test
    fun `the reason vocabulary matches the shared file`() {
        val file = File("../../WhelkKit/Tests/WhelkKitTests/Fixtures/wire/error-reasons.txt")
        val listed =
            file
                .readLines()
                .map { it.trim() }
                .filter { it.isNotEmpty() && !it.startsWith("#") }

        val known = ErrorReason.entries.filter { it != ErrorReason.UNKNOWN }.map { it.wire }
        assertEquals("the shared file and this client disagree about the reasons", listed, known)
        assertEquals(54, listed.size)
    }
}
