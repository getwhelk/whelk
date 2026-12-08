package app.whelk.core.event

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.whelk_core.TailStopReason
import uniffi.whelk_core.tailStoppedEventJson

class TailStopRecordTest {
    @Test
    fun every_stop_reason_records_a_person_facing_event_keyed_for_reattach() {
        val reasons =
            mapOf(
                TailStopReason.HUB_UNREACHABLE to "hub_unreachable",
                TailStopReason.WRITES_FAILING to "writes_failing",
                TailStopReason.UNDECODABLE_FRAME to "undecodable_frame",
            )
        val sentences = mutableSetOf<String>()
        for ((reason, wire) in reasons) {
            val json = tailStoppedEventJson(reason)
            val event = WhelkJson.decodeFromString(SessionEvent.serializer(), json)
            assertTrue(
                "$reason: a stopped tail leaves an error on the record, not a silent return",
                event is SessionEvent.Failure,
            )
            val error = (event as SessionEvent.Failure).payload
            assertEquals(
                "$reason: the record is keyed so every client renders localized copy",
                ErrorReason.ARMED_TAIL_STOPPED,
                error.messageKey,
            )
            assertEquals(
                "$reason: the record names which of the three typed reasons stopped the tail",
                wire,
                error.messageArgs?.get("reason"),
            )
            assertTrue("$reason: a fallback sentence is carried", error.message.isNotBlank())
            sentences += error.message
        }
        assertTrue(
            "the unreachable stop offers to reconnect",
            sentences.any { it.contains("Open it again") },
        )
        assertEquals(
            "each of the three reasons reads differently, so the person learns which stopped it",
            3,
            sentences.size,
        )
    }
}
