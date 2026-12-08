package app.whelk.core.event

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File

class SessionEventCodingTest {
    private val fixtures: List<String> by lazy {
        val file = File("../../WhelkKit/Tests/WhelkKitTests/Fixtures/wire/samples.jsonl")
        assertTrue(
            "shared wire fixtures not found at ${file.absolutePath} — the three suites " +
                "must load the same file or the coupling is only asserted, not enforced",
            file.exists(),
        )
        file.readLines().map { it.trim() }.filter { it.isNotEmpty() }
    }

    private fun tree(json: String) = Json.parseToJsonElement(json)

    @Test
    fun `the shared fixture line count is pinned`() {
        assertEquals(
            "shared wire fixture line count drifted; a wire change bumps every suite's pin together",
            51,
            fixtures.size,
        )
    }

    @Test
    fun `every shared fixture round-trips`() {
        assertTrue("fixture file is empty", fixtures.isNotEmpty())
        for (line in fixtures) {
            val event = WhelkJson.decodeFromString(SessionEvent.serializer(), line)
            val reencoded = WhelkJson.encodeToString(SessionEvent.serializer(), event)
            assertEquals(
                "round-trip differs for: $line",
                tree(line),
                tree(reencoded),
            )
        }
    }

    @Test
    fun `every fixture decodes to a recognized type`() {
        for (line in fixtures) {
            val event = WhelkJson.decodeFromString(SessionEvent.serializer(), line)
            assertTrue(
                "fixture decoded to Unrecognized, so this build is missing a type: $line",
                event !is SessionEvent.Unrecognized,
            )
        }
    }

    @Test
    fun `a value this build has no name for reads as unknown and the event still lands`() {
        val file = File("../../WhelkKit/Tests/WhelkKitTests/Fixtures/wire/unknown-values.jsonl")
        assertTrue("shared unknown-value fixtures not found at ${file.absolutePath}", file.exists())
        val lines = file.readLines().map { it.trim() }.filter { it.isNotEmpty() }
        assertEquals(5, lines.size)
        for (line in lines) {
            when (val event = WhelkJson.decodeFromString(SessionEvent.serializer(), line)) {
                is SessionEvent.Start -> assertEquals(Role.UNKNOWN, event.payload.role)
                is SessionEvent.Delta -> assertEquals(Channel.UNKNOWN, event.payload.channel)
                is SessionEvent.End -> assertEquals(StopReason.UNKNOWN, event.payload.stopReason)
                is SessionEvent.ToolEnd -> assertEquals(ToolCallStatus.UNKNOWN, event.payload.status)
                is SessionEvent.Failure -> assertEquals(ErrorCode.UNKNOWN, event.payload.code)
                else -> throw AssertionError("$line decoded as $event, not its named event")
            }
        }
    }

    @Test
    fun `unknown events round-trip verbatim`() {
        val file = File("../../WhelkKit/Tests/WhelkKitTests/Fixtures/wire/unknown-events.jsonl")
        assertTrue("shared unknown-event fixtures not found at ${file.absolutePath}", file.exists())
        val lines = file.readLines().map { it.trim() }.filter { it.isNotEmpty() }
        assertEquals(5, lines.size)

        for (line in lines) {
            val event = WhelkJson.decodeFromString(SessionEvent.serializer(), line)
            assertTrue(
                "this build now recognizes $line, so it is no longer an unknown-event case",
                event is SessionEvent.Unrecognized,
            )
            assertEquals(
                "fields were lost re-encoding $line",
                tree(line),
                tree(WhelkJson.encodeToString(SessionEvent.serializer(), event)),
            )
        }
    }

    @Test
    fun `every fixture type tag is covered at least once`() {
        val expected =
            setOf(
                "message_start",
                "message_delta",
                "message_end",
                "tool_call_start",
                "tool_call_update",
                "tool_call_output",
                "tool_call_end",
                "child_session_start",
                "child_session_end",
                "child_session_waiting",
                "permission_request",
                "permission_resolved",
                "error",
                "done",
                "agent_boundary",
                "prompt_queued",
                "prompt_dequeued",
                "turn_accepted",
                "context_snapshot",
                "verdict",
                "card_edit",
                "hunk_reverted",
                "council_start",
                "council_review",
                "council_end",
            )
        val seen =
            fixtures
                .map {
                    (tree(it) as JsonObject)["type"]!!.jsonPrimitive.content
                }.toSet()
        assertEquals("the fixture file no longer covers every event type", expected, seen)
    }

    @Test
    fun `an unknown type decodes to Unrecognized`() {
        val event =
            WhelkJson.decodeFromString(
                SessionEvent.serializer(),
                """{"type":"telepathy_start","message_id":"m1"}""",
            )
        assertTrue("must not fail the decode", event is SessionEvent.Unrecognized)
        assertEquals("telepathy_start", (event as SessionEvent.Unrecognized).tag)
    }

    @Test
    fun `an unknown tool result part kind degrades to text`() {
        val event =
            WhelkJson.decodeFromString(
                SessionEvent.serializer(),
                """{"type":"tool_call_end","tool_call_id":"t1","status":"completed",""" +
                    """"parts":[{"kind":"hologram","text":"fallback"}]}""",
            )
        val parts = (event as SessionEvent.ToolEnd).payload.parts
        assertEquals(listOf(ToolResultPart.Text("fallback")), parts)
    }

    @Test
    fun `a known part kind missing a required field is an error, not a future kind`() {
        val thrown =
            runCatching {
                WhelkJson.decodeFromString(
                    SessionEvent.serializer(),
                    """{"type":"tool_call_end","tool_call_id":"t1","status":"completed",""" +
                        """"parts":[{"kind":"diff","path":"a.rs"}]}""",
                )
            }.exceptionOrNull()
        assertTrue("a malformed diff part must not silently become text", thrown != null)
    }

    @Test
    fun `an event object with no type is rejected`() {
        val thrown =
            runCatching {
                WhelkJson.decodeFromString(SessionEvent.serializer(), """{"message_id":"m1"}""")
            }.exceptionOrNull()
        assertTrue("an event with no type tag must not decode", thrown != null)
    }

    @Test
    fun `a snapshot limit this build does not know reads as unknown`() {
        val json =
            """{"type":"context_snapshot","message_id":"m1","mention":"docs/",""" +
                """"text":"x","files":[],"limit":"quota"}"""

        val event = WhelkJson.decodeFromString(SessionEvent.serializer(), json)

        val mention = event as SessionEvent.Mention
        assertEquals(SnapshotLimit.UNKNOWN, mention.payload.limit)
        assertEquals("x", mention.payload.text)
    }

    @Test
    fun `a snapshot with no files still writes the key`() {
        val event =
            SessionEvent.Mention(
                ContextSnapshot(
                    messageId = "m1",
                    mention = ".",
                    text = "",
                    files = emptyList(),
                    limit = SnapshotLimit.EXCLUDED,
                ),
            )

        val json = WhelkJson.encodeToString(SessionEvent.serializer(), event)

        assertTrue("files must be written even when empty", json.contains("\"files\":[]"))
    }
}
