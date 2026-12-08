package app.whelk.core.event

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.longOrNull
import kotlinx.serialization.json.put
import kotlinx.serialization.json.putJsonArray
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.whelk_core.TimedEvent
import uniffi.whelk_core.WaitingList
import uniffi.whelk_core.WaitingSession
import uniffi.whelk_core.waitingForYou
import java.io.File

class WaitingForYouParityTest {
    private val cases by lazy {
        val file = File("../../WhelkKit/Tests/WhelkKitTests/Fixtures/wire/waiting-for-you.json")
        assertTrue("shared waiting fixture not found at ${file.absolutePath}", file.exists())
        Json
            .parseToJsonElement(file.readText())
            .jsonObject["cases"]!!
            .jsonArray
            .map { it.jsonObject }
    }

    private fun eventJson(value: JsonElement): String =
        (value as? JsonPrimitive)?.takeIf { it.isString }?.content ?: value.toString()

    private fun sessions(case: JsonObject): List<WaitingSession> =
        case["sessions"]!!.jsonArray.map { it.jsonObject }.map { session ->
            WaitingSession(
                conversationId = session["conversation_id"]!!.jsonPrimitive.content,
                title = session["title"]!!.jsonPrimitive.content,
                events =
                    session["events"]!!.jsonArray.map { it.jsonObject }.map { row ->
                        TimedEvent(row["timestamp_ms"]!!.jsonPrimitive.longOrNull, eventJson(row["event"]!!))
                    },
            )
        }

    private fun json(list: WaitingList): JsonObject =
        buildJsonObject {
            putJsonArray("items") {
                list.items.forEach { item ->
                    add(
                        buildJsonObject {
                            put("conversation_id", item.conversationId)
                            put("session_title", item.sessionTitle)
                            put("request_id", item.requestId)
                            put("label", item.label.name.lowercase())
                            put("waits_on", item.waitsOn)
                            put("asked_at_ms", item.askedAtMs?.let { JsonPrimitive(it) } ?: JsonNull)
                        },
                    )
                }
            }
            putJsonArray("unreadable") { list.unreadable.forEach { add(JsonPrimitive(it)) } }
        }

    @Test
    fun `the list gives the core's answer for every shared case`() {
        assertEquals("the shared waiting fixture changed; update all three suites", 17, cases.size)
        for (case in cases) {
            assertEquals(case["name"].toString(), case["expect"], json(waitingForYou(sessions(case))))
        }
    }

    @Test
    fun `each item carries the request the card answers`() {
        val item = waitingForYou(sessions(cases[0])).items.single()
        val request = WhelkJson.decodeFromString(PermissionRequest.serializer(), item.requestJson)
        assertEquals("p1", request.requestId)
        assertEquals(listOf("Allow once", "Deny"), request.options.map { it.label })
    }
}
