package app.whelk.core.storage

import app.whelk.core.LogDecodeException
import app.whelk.core.TimedSessionEvent
import app.whelk.core.event.Channel
import app.whelk.core.event.MessageDelta
import app.whelk.core.event.MessageEnd
import app.whelk.core.event.MessageStart
import app.whelk.core.event.Role
import app.whelk.core.event.SessionEvent
import app.whelk.core.event.StopReason
import app.whelk.core.event.WhelkJson
import app.whelk.core.foldEvents
import org.junit.Assert.assertEquals
import org.junit.Assert.assertThrows
import org.junit.Test
import uniffi.whelk_core.TimedEvent
import uniffi.whelk_record.EventCursor

class ResumableTranscriptTest {
    private val events =
        listOf(
            SessionEvent.Start(MessageStart(messageId = "u1", role = Role.USER)),
            SessionEvent.Delta(MessageDelta("u1", Channel.TEXT, "ask")),
            SessionEvent.End(MessageEnd("u1", StopReason.NATURAL)),
            SessionEvent.Start(MessageStart(messageId = "a1", role = Role.ASSISTANT)),
            SessionEvent.Delta(MessageDelta("a1", Channel.TEXT, "first ")),
            SessionEvent.Delta(MessageDelta("a1", Channel.TEXT, "try")),
            SessionEvent.Start(MessageStart(messageId = "a2", role = Role.ASSISTANT, supersedes = "a1")),
            SessionEvent.Delta(MessageDelta("a2", Channel.TEXT, "second")),
            SessionEvent.End(MessageEnd("a2", StopReason.NATURAL)),
            SessionEvent.Done,
            SessionEvent.Start(MessageStart(messageId = "u2", role = Role.USER)),
            SessionEvent.Delta(MessageDelta("u2", Channel.TEXT, "more")),
            SessionEvent.Delta(MessageDelta("u2", Channel.TEXT, " and more")),
        )

    private val rows =
        events.mapIndexed { index, event ->
            CursoredEvent(
                cursor = EventCursor(seq = index + 1L, device = "d"),
                timed =
                    TimedEvent(
                        timestampMs = 1_700_000_000_000L + index,
                        eventJson = WhelkJson.encodeToString(SessionEvent.serializer(), event),
                    ),
            )
        }

    private fun after(
        log: List<CursoredEvent>,
        cursor: EventCursor?,
    ): List<CursoredEvent> = if (cursor == null) log else log.filter { it.cursor.seq > cursor.seq }

    private fun fullFold(end: Int) =
        foldEvents(
            events.take(end).mapIndexed { index, event ->
                TimedSessionEvent(1_700_000_000_000L + index, event)
            },
        )

    @Test
    fun `each patch spliced in order equals a full fold at every prefix`() {
        val live = ResumableTranscript()
        for (end in 1..rows.size) {
            val log = rows.take(end)
            assertEquals("prefix $end", fullFold(end), live.state(log.size) { after(log, it) })
        }
    }

    @Test
    fun `a row that lands inside the folded part restarts the fold`() {
        val live = ResumableTranscript()
        val partial = rows.filterIndexed { index, _ -> index != 1 }.take(5)
        live.state(partial.size) { after(partial, it) }
        val whole = rows.take(7)
        assertEquals(fullFold(7), live.state(whole.size) { after(whole, it) })
    }

    @Test
    fun `a read from an older snapshot keeps the newest state`() {
        val live = ResumableTranscript()
        val newest = live.state(rows.size) { after(rows, it) }
        val older = rows.take(3)
        assertEquals(newest, live.state(older.size) { after(older, it) })
        assertEquals(fullFold(rows.size), live.state(rows.size) { after(rows, it) })
    }

    @Test
    fun `an unreadable row is a decode failure`() {
        val live = ResumableTranscript()
        val broken = listOf(CursoredEvent(EventCursor(1, "d"), TimedEvent(0, "{not json")))
        assertThrows(LogDecodeException::class.java) { live.state(1) { broken } }
    }
}
