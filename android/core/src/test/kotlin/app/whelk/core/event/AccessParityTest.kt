package app.whelk.core.event

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.long
import kotlinx.serialization.json.put
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.whelk_core.AccessView
import uniffi.whelk_core.DerivedOutput
import uniffi.whelk_core.RedactionReason
import uniffi.whelk_core.accessHighest
import uniffi.whelk_core.accessView
import java.io.File
import uniffi.whelk_core.AccessLabel as CoreLabel

class AccessParityTest {
    private val fixture: JsonObject by lazy {
        val file = File("../../WhelkKit/Tests/WhelkKitTests/Fixtures/wire/access-checks.json")
        assertTrue("shared access fixture not found at ${file.absolutePath}", file.exists())
        Json.parseToJsonElement(file.readText()).jsonObject
    }

    private fun coreLabel(element: JsonElement?): CoreLabel? =
        (element as? JsonObject)?.let {
            CoreLabel(it["label"]!!.jsonPrimitive.content, it["rank"]!!.jsonPrimitive.long.toUInt())
        }

    private fun json(view: AccessView): JsonObject =
        when (view) {
            is AccessView.Shown -> buildJsonObject { put("shown", view.text) }
            is AccessView.Redacted ->
                buildJsonObject {
                    put("redacted", if (view.reason == RedactionReason.UNRECORDED) "unrecorded" else "not_cleared")
                    view.label?.let { put("label", it) }
                }
        }

    @Test
    fun `the view check gives the core's answer for every shared case`() {
        val cases = fixture["view"]!!.jsonArray
        assertEquals("the shared access fixture changed; update all three suites", 11, cases.size)
        for (case in cases.map { it.jsonObject }) {
            val output = case["output"]!!.jsonObject
            val view =
                accessView(
                    DerivedOutput(output["text"]!!.jsonPrimitive.content, coreLabel(output["access"])),
                    case["viewer"]!!.jsonArray.map { it.jsonPrimitive.content },
                )
            assertEquals(case["name"].toString(), case["expect"], json(view))
        }
    }

    @Test
    fun `the combination rule gives the core's answer for every shared case`() {
        for (case in fixture["highest"]!!.jsonArray.map { it.jsonObject }) {
            val labels = case["labels"]!!.jsonArray.mapNotNull { coreLabel(it) }
            assertEquals(case["name"].toString(), coreLabel(case["expect"]), accessHighest(labels))
        }
    }

    private fun accessOf(event: SessionEvent): AccessLabel? =
        when (event) {
            is SessionEvent.Start -> event.payload.access
            is SessionEvent.ToolStart -> event.payload.access
            is SessionEvent.Mention -> event.payload.access
            else -> null
        }

    @Test
    fun `every side reads the same label or none from the same bytes`() {
        val cases = fixture["decode"]!!.jsonArray
        assertEquals(14, cases.size)
        for (case in cases.map { it.jsonObject }) {
            val access = case["access"] ?: JsonNull
            val expected =
                (case["expect"] as? JsonObject)?.let {
                    AccessLabel(it["label"]!!.jsonPrimitive.content, it["rank"]!!.jsonPrimitive.long)
                }
            val events =
                listOf(
                    """{"type":"message_start","message_id":"m","role":"assistant","access":$access}""",
                    """{"type":"tool_call_start","tool_call_id":"t","message_id":"m","name":"n","access":$access}""",
                    """{"type":"context_snapshot","message_id":"m","mention":"docs/","text":"","files":[],"access":$access}""",
                )
            for (line in events) {
                val event = WhelkJson.decodeFromString(SessionEvent.serializer(), line)
                assertFalse("${case["name"]} lost its event", event is SessionEvent.Unrecognized)
                assertEquals("${case["name"]} in $line", expected, accessOf(event))
            }
        }
    }

    @Test
    fun `a label survives a round trip and no label writes no key`() {
        val labeled =
            """{"type":"message_start","message_id":"m","role":"assistant",""" +
                """"access":{"label":"team","rank":1}}"""
        val event = WhelkJson.decodeFromString(SessionEvent.serializer(), labeled)
        assertEquals(
            Json.parseToJsonElement(labeled),
            Json.parseToJsonElement(WhelkJson.encodeToString(SessionEvent.serializer(), event)),
        )
        val bare =
            WhelkJson.encodeToString(
                SessionEvent.serializer(),
                SessionEvent.Start(MessageStart("m", Role.ASSISTANT)),
            )
        assertFalse(bare.contains("access"))
    }
}
