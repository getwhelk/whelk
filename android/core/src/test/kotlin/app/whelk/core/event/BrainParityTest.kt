package app.whelk.core.event

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.whelk_core.BrainCall
import uniffi.whelk_core.BrainSource
import uniffi.whelk_core.brainAbstainLine
import uniffi.whelk_core.brainAnswer
import uniffi.whelk_core.brainCitations
import uniffi.whelk_core.brainSourceLine
import uniffi.whelk_core.factValidity
import java.io.File

class BrainParityTest {
    private val fixture: JsonObject by lazy {
        val file = File("../../WhelkKit/Tests/WhelkKitTests/Fixtures/wire/brain-answers.json")
        assertTrue("shared brain fixture not found at ${file.absolutePath}", file.exists())
        Json.parseToJsonElement(file.readText()).jsonObject
    }

    private fun cases(key: String) = fixture[key]!!.jsonArray.map { it.jsonObject }

    private fun text(element: JsonElement?): String? = element?.takeIf { it != JsonNull }?.jsonPrimitive?.content

    @Test
    fun everyToolResultReadsAsTheFixtureSays() {
        val cases = cases("answers")
        assertEquals("the shared brain fixture changed; update all three suites", 8, cases.size)
        for (case in cases) {
            val answer = brainAnswer(text(case["tool"])!!, text(case["result"])!!)
            val expected = case["expect"] as? JsonObject
            val name = text(case["name"])
            assertEquals(name, expected == null, answer == null)
            val ids =
                expected
                    ?.get("facts")
                    ?.jsonArray
                    ?.map { text(it.jsonObject["id"]) }
                    .orEmpty()
            assertEquals(name, ids, answer?.facts?.map { it.id }.orEmpty())
            assertEquals(name, expected?.get("entities")?.jsonArray?.size ?: 0, answer?.entities?.size ?: 0)
        }
    }

    @Test
    fun everyAnswerCitesTheFactsTheFixtureNames() {
        val cases = cases("citations")
        assertEquals("the shared brain fixture changed; update all three suites", 4, cases.size)
        for (case in cases) {
            val calls =
                case["calls"]!!.jsonArray.map {
                    BrainCall(text(it.jsonObject["name"])!!, text(it.jsonObject["result"])!!)
                }
            val cited = brainCitations(text(case["text"])!!, calls).map { it.id }
            assertEquals(text(case["name"]), case["expect"]!!.jsonArray.map { text(it) }, cited)
        }
    }

    @Test
    fun everySourceReadsAsTheFixtureLine() {
        val cases = cases("source_lines")
        assertEquals("the shared brain fixture changed; update all three suites", 3, cases.size)
        for (case in cases) {
            val raw = case["source"]!!.jsonObject
            val source =
                BrainSource(
                    text(raw["source"])!!,
                    text(raw["at"]),
                    text(raw["seat"]),
                    text(raw["agent"]),
                    text(raw["url"]),
                )
            assertEquals(text(case["name"]), text(case["expect"]), brainSourceLine(source))
        }
    }

    @Test
    fun everyFactValidityReadsAsTheFixtureSays() {
        val cases = cases("validity")
        assertEquals("the shared brain fixture changed; update all three suites", 4, cases.size)
        for (case in cases) {
            val got = factValidity(text(case["valid_at"]), text(case["invalid_at"]))
            val expected = case["expect"]!!.jsonObject
            val name = text(case["name"])
            assertEquals(name, expected["current"]!!.jsonPrimitive.content.toBoolean(), got.current)
            assertEquals(name, text(expected["label"]), got.label)
        }
    }

    @Test
    fun everyAbstainReadsAsTheFixtureSays() {
        val cases = cases("abstain")
        assertEquals("the shared brain fixture changed; update all three suites", 2, cases.size)
        for (case in cases) {
            assertEquals(text(case["name"]), text(case["expect"]), brainAbstainLine(text(case["reason"])))
        }
    }
}
