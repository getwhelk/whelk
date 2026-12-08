package app.whelk.core.event

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class MessageTimeCodingTest {
    private fun decode(json: String): TranscriptMessage =
        WhelkJson.decodeFromString(TranscriptMessage.serializer(), json)

    @Test
    fun `the time decodes from the key the core writes`() {
        val message =
            decode(
                """{"id":"m1","role":"assistant","started_at_ms":1700000000000}""",
            )
        assertEquals(1_700_000_000_000L, message.startedAtMs)
    }

    @Test
    fun `a message with no time decodes rather than failing`() {
        assertNull(decode("""{"id":"m1","role":"assistant"}""").startedAtMs)
    }

    @Test
    fun `the camelCase spelling is not the key`() {
        val message =
            decode(
                """{"id":"m1","role":"assistant","startedAtMs":1700000000000}""",
            )
        assertNull(
            "camelCase must not satisfy the field, or the two sides could disagree and pass",
            message.startedAtMs,
        )
    }
}
