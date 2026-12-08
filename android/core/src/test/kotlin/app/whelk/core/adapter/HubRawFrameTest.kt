package app.whelk.core.adapter

import app.whelk.core.event.SessionEvent
import app.whelk.core.event.WhelkJson
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class HubRawFrameTest {
    @Test
    fun the_raw_frame_keeps_a_field_the_native_event_never_models() {
        val frame =
            """{"type":"message_delta","message_id":"m1","channel":"text","text":"hi","provenance":"server-x"}"""
        val received = WhelkHubAdapter.rawFrameReceived(frame, 7L)
        assertNotNull("a decodable frame is carried", received)
        received!!

        assertEquals(7L, received.seq)
        assertEquals(
            "the tail is handed the verbatim wire frame, so a field the native SessionEvent does not declare still reaches whelk_core::session_tail verbatim, instead of being flattened through the native type at the adapter",
            frame,
            received.raw,
        )
        assertTrue(received.raw.contains("provenance"))

        val reencoded = WhelkJson.encodeToString(SessionEvent.serializer(), received.event)
        assertFalse(
            "re-encoding the decoded native event is the RD-1067 loss: the field the native type does not model is gone, which is why the raw frame is handed through instead",
            reencoded.contains("provenance"),
        )
    }

    @Test
    fun an_undecodable_frame_is_not_carried_as_a_raw_frame() {
        assertNull(
            "an undecodable frame yields no raw carrier, so the adapter falls back to a recordable decode error",
            WhelkHubAdapter.rawFrameReceived("{\"type\":", 3L),
        )
    }
}
