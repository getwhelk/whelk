package app.whelk.core

import app.whelk.core.event.Channel
import app.whelk.core.event.MessageDelta
import app.whelk.core.event.MessageStart
import app.whelk.core.event.Role
import app.whelk.core.event.SessionEvent
import app.whelk.core.event.WhelkJson
import org.junit.Assert.assertEquals
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test

class LogDecodeTest {
    @Test
    fun `an unknown event type folds cleanly and is not a decode failure`() {
        val events =
            listOf(
                SessionEvent.Start(MessageStart(messageId = "m1", role = Role.ASSISTANT)),
                SessionEvent.Delta(MessageDelta("m1", Channel.TEXT, "hello")),
                SessionEvent.Unrecognized("telepathy_start"),
                SessionEvent.Done,
            )
        val state = foldEvents(events.untimed())
        assertEquals(1, state.messages.size)
        assertEquals("hello", state.messages.single().text)
    }

    @Test
    fun `an unknown type survives a round trip through the wire`() {
        val encoded =
            WhelkJson.encodeToString(
                SessionEvent.serializer(),
                SessionEvent.Unrecognized("telepathy_start"),
            )
        assertTrue(encoded.contains("telepathy_start"))
        assertEquals(
            SessionEvent.Unrecognized("telepathy_start"),
            WhelkJson.decodeFromString(SessionEvent.serializer(), encoded),
        )
    }

    @Test
    fun `a malformed stored row is a decode failure, not a silent omission`() {
        val thrown =
            assertThrows(Exception::class.java) {
                WhelkJson.decodeFromString(SessionEvent.serializer(), """{"not":"an event"}""")
            }
        assertTrue("a row with no type tag must not decode", thrown != null)
    }
}
