package app.whelk.core.routing

import app.whelk.core.TimedSessionEvent
import app.whelk.core.event.ErrorCode
import app.whelk.core.event.ErrorReason
import app.whelk.core.event.SessionEvent
import app.whelk.core.event.TranscriptState
import app.whelk.core.event.WhelkJson
import app.whelk.core.foldEvents
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.whelk_core.RoutingRefusal
import uniffi.whelk_core.TimedEvent
import uniffi.whelk_core.foldEventLog
import uniffi.whelk_core.routingRefusalKey

class UnroutableErrorTest {
    private val sentence = "No server is configured yet. Add one in Settings, then send this again."

    private val userTurn =
        listOf(
            """{"type":"message_start","message_id":"u1","role":"user"}""",
            """{"type":"message_delta","message_id":"u1","channel":"text","text":"hello"}""",
            """{"type":"message_end","message_id":"u1","stop_reason":"natural"}""",
        )

    @Test
    fun `the no-server error writes its code and its reason`() {
        val error = Route.Unroutable(routingRefusalKey(RoutingRefusal.NO_SERVER)).error(sentence)
        val line = WhelkJson.encodeToString(SessionEvent.serializer(), SessionEvent.Failure(error))
        val written = WhelkJson.parseToJsonElement(line).jsonObject

        assertEquals("unknown", written["code"]?.jsonPrimitive?.content)
        assertEquals("no_server", written["message_key"]?.jsonPrimitive?.content)
    }

    @Test
    fun `a conversation that hit the no-server error folds`() {
        val error = Route.Unroutable(routingRefusalKey(RoutingRefusal.NO_SERVER)).error(sentence)
        val events =
            userTurn.map { WhelkJson.decodeFromString(SessionEvent.serializer(), it) } +
                listOf(SessionEvent.Failure(error), SessionEvent.Done)

        val state = foldEvents(events.map { TimedSessionEvent(timestampMs = null, event = it) })

        assertEquals(1, state.messages.size)
        assertEquals(ErrorReason.NO_SERVER, state.turnError?.messageKey)
    }

    @Test
    fun `a no-model error keeps the user turn, its reason and its server argument`() {
        val error =
            app.whelk.core.event.SessionError(
                code = ErrorCode.UNKNOWN,
                message = "No model is known for mac-studio yet.",
                underlying = "router: no_server",
                messageKey = ErrorReason.NO_MODEL_KNOWN,
                messageArgs = mapOf("server" to "mac-studio"),
            )
        val events =
            userTurn.map { WhelkJson.decodeFromString(SessionEvent.serializer(), it) } +
                listOf(SessionEvent.Failure(error), SessionEvent.Done)

        val state = foldEvents(events.map { TimedSessionEvent(timestampMs = null, event = it) })

        assertEquals(1, state.messages.size)
        assertEquals(ErrorReason.NO_MODEL_KNOWN, state.turnError?.messageKey)
        assertEquals("mac-studio", state.turnError?.messageArgs?.get("server"))
    }

    @Test
    fun `an old log with a code-less error still folds`() {
        val lines =
            userTurn +
                listOf(
                    """{"type":"error","message":"$sentence","underlying":"router: no_server"}""",
                    """{"type":"done"}""",
                )

        val folded = foldEventLog(lines.map { TimedEvent(timestampMs = null, eventJson = it) })

        assertTrue("whelk-core refused a log with a code-less error", folded.isNotEmpty())
        val state = WhelkJson.decodeFromString(TranscriptState.serializer(), folded)
        assertEquals(ErrorCode.UNKNOWN, state.turnError?.code)
        assertEquals(sentence, state.turnError?.message)
    }
}
