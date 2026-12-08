package app.whelk.core.chat

import app.whelk.core.event.TranscriptState
import app.whelk.core.event.WhelkJson
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.boolean
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.whelk_core.OutboxEntry
import uniffi.whelk_core.OutboxState
import uniffi.whelk_core.TimedEvent
import uniffi.whelk_core.deliverFollowUps
import uniffi.whelk_core.foldEventLog
import uniffi.whelk_core.followUpRoute
import uniffi.whelk_core.nextFollowUp
import java.io.File

class OutboxFixtureTest {
    private val fixture =
        Json
            .parseToJsonElement(
                File("../../WhelkKit/Tests/WhelkKitTests/Fixtures/wire/outbox.json").readText(),
            ).jsonObject

    private fun cases(key: String) = fixture.getValue(key).jsonArray.map { it.jsonObject }

    private fun JsonObject.flag(key: String) = getValue(key).jsonPrimitive.boolean

    private fun JsonObject.text(key: String) = getValue(key).jsonPrimitive.content

    private fun JsonObject.lines(key: String) = getValue(key).jsonArray.map { it.toString() }

    @Test
    fun the_shared_rule_matches_the_fixture_on_every_case() {
        assertEquals(
            "the shared outbox fixture changed; update all three suites",
            listOf(4, 5, 1, 4),
            listOf("routes", "next", "folds", "deliveries").map { cases(it).size },
        )
        cases("routes").forEach {
            val route = followUpRoute(it.flag("turn_running"), it.flag("follow_ups_waiting"), it.flag("steers"))
            assertEquals(it.toString(), it.text("route").uppercase(), route.name)
        }
        cases("next").forEach { case ->
            val entries =
                case.getValue("entries").jsonArray.map { it.jsonObject }.map {
                    OutboxEntry(it.text("id"), it.flag("follow_up"), OutboxState.valueOf(it.text("state").uppercase()))
                }
            val next = nextFollowUp(entries, case.flag("armed"), case.flag("turn_idle"), case.flag("sending"))
            assertEquals(case.toString(), case.getValue("next").jsonPrimitive.contentOrNull, next)
        }
        cases("folds").forEach { case ->
            val folded = foldEventLog(case.lines("log").map { TimedEvent(null, it) })
            val state = WhelkJson.decodeFromString(TranscriptState.serializer(), folded)
            val expected =
                case.getValue("queued").jsonArray.map {
                    it.jsonObject.text("id") to
                        it.jsonObject.text("state")
                }
            assertEquals(expected, state.queuedPrompts.map { it.id to it.state.name.lowercase() })
        }
        cases("deliveries").forEach { case ->
            val appended = deliverFollowUps(case.lines("recorded"), case.lines("incoming"))
            assertEquals(case.getValue("appended").jsonArray, JsonArray(appended.map { Json.parseToJsonElement(it) }))
        }
    }
}
