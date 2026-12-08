package app.whelk.core.event

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File

class FoldStateFixtureTest {
    private val text: String by lazy {
        val file = File("../../WhelkKit/Tests/WhelkKitTests/Fixtures/wire/fold-state.json")
        assertTrue(
            "the shared fold-state fixture is not at ${file.absolutePath} — the three " +
                "suites must load the same file or the coupling is only asserted",
            file.exists(),
        )
        file.readText()
    }

    private val raw: JsonObject by lazy { Json.parseToJsonElement(text).jsonObject }

    private val state: TranscriptState by lazy {
        WhelkJson.decodeFromString(TranscriptState.serializer(), text)
    }

    @Test
    fun `the fixture's field set is the one this mirror was written against`() {
        assertEquals(
            "the fold's state gained or lost a field. Add it to this mirror and to " +
                "Swift's in the same change, then update this set: a field only the " +
                "core names is one every client drops in silence.",
            setOf(
                "messages",
                "boundaries",
                "turn_error",
                "pending_permission",
                "queued_prompts",
                "phase",
                "councils",
            ),
            raw.keys,
        )

        assertEquals(
            "the folded message gained or lost a field; the same applies",
            setOf(
                "id",
                "role",
                "model",
                "server",
                "supersedes",
                "segments",
                "stop_reason",
                "usage",
                "error",
                "started_at_ms",
                "first_delta_at_ms",
                "ended_at_ms",
                "output_tokens",
                "mentions",
            ),
            raw["messages"]!!.jsonArray[0].jsonObject.keys,
        )

        assertEquals(
            "TranscriptBoundary gained or lost a field",
            setOf(
                "armed",
                "harness",
                "host",
                "workspace",
                "session_id",
                "seeded_from_transcript",
                "after_message_count",
            ),
            raw["boundaries"]!!.jsonArray[0].jsonObject.keys,
        )

        assertEquals(
            "QueuedPrompt gained or lost a field",
            setOf("id", "text", "reason", "not_before", "state"),
            raw["queued_prompts"]!!.jsonArray[0].jsonObject.keys,
        )

        val toolCall =
            raw["messages"]!!
                .jsonArray[0]
                .jsonObject["segments"]!!
                .jsonArray
                .first { "ToolCall" in it.jsonObject }
                .jsonObject["ToolCall"]!!
                .jsonObject
        assertEquals(
            "ToolCallView gained or lost a field",
            setOf("id", "name", "arguments", "status", "result", "parts", "model_view", "source"),
            toolCall.keys,
        )
    }

    @Test
    fun `every field in the fixture arrives through this mirror`() {
        assertEquals(1, state.messages.size)
        assertEquals(1, state.boundaries.size)
        assertTrue(state.isStreaming)
        assertNotNull(state.turnError)
        assertNotNull(state.pendingPermission)
        assertEquals(1, state.queuedPrompts.size)
        assertTrue("a parked turn is running", state.phase.isRunning)
        assertEquals(SessionPhase.AwaitingApproval, state.phase)
        assertTrue("the canonical phase is running", state.phase.isRunning)

        val message = state.messages[0]
        assertEquals("m1", message.id)
        assertEquals("qwen3", message.model)
        assertEquals("http://hub.local:41235", message.server)
        assertEquals("m0", message.supersedes)
        assertEquals("every Segment variant is covered", 3, message.segments.size)
        assertNotNull(message.stopReason)
        assertEquals(33L, message.usage?.totalTokens)
        assertNotNull(message.error)
        assertEquals(1_700_000_000_000L, message.startedAtMs)
        assertEquals(1_700_000_000_500L, message.firstDeltaAtMs)
        assertEquals(1_700_000_001_000L, message.endedAtMs)
        assertEquals(42u, message.outputTokens)
        assertEquals("RD-631's field, which this mirror dropped", 1, message.mentions.size)
        assertEquals(
            ModelView(
                listOf("items.title"),
                ".whelk/results/s1/t1.txt",
                listOf(Redacted("github-token", 1)),
            ),
            message.toolCalls.single().modelView,
        )

        val boundary = state.boundaries[0]
        assertTrue(boundary.armed)
        assertEquals("whelk_daemon", boundary.harness)
        assertEquals("http://hub.local:41235", boundary.host)
        assertEquals("/w", boundary.workspace)
        assertEquals("s1", boundary.sessionId)
        assertTrue(boundary.seededFromTranscript)
        assertEquals(1L, boundary.afterMessageCount)

        val queued = state.queuedPrompts[0]
        assertEquals("q1", queued.id)
        assertEquals("later", queued.text)
        assertEquals(1_700_000_001L, queued.notBefore)
        assertEquals(QueueReason.FOLLOW_UP, queued.reason)
        assertEquals(QueuedPromptState.FAILED, queued.state)
    }
}
