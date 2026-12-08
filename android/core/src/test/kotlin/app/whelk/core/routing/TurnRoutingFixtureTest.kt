package app.whelk.core.routing

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.boolean
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.whelk_core.Availability
import uniffi.whelk_core.Placement
import uniffi.whelk_core.RosterServer
import uniffi.whelk_core.TurnRouting
import uniffi.whelk_core.classifyTask
import uniffi.whelk_core.decodeRoutingRules
import uniffi.whelk_core.routeTurn
import uniffi.whelk_core.routerTaskKey
import uniffi.whelk_core.routingPreferenceFromStored
import uniffi.whelk_core.routingRefusalKey
import uniffi.whelk_core.taskConfidenceKey
import java.io.File

class TurnRoutingFixtureTest {
    private fun cases(name: String): List<JsonObject> =
        File("../../WhelkKit/Tests/WhelkKitTests/Fixtures/wire/$name")
            .readLines()
            .filter { it.isNotEmpty() }
            .map { Json.parseToJsonElement(it).jsonObject }

    private fun JsonObject.text(key: String): String? = (get(key) ?: JsonNull).jsonPrimitive.contentOrNull

    private fun availability(value: String): Availability =
        when (value) {
            "available" -> Availability.AVAILABLE
            "not_downloaded" -> Availability.NOT_DOWNLOADED
            "too_long" -> Availability.TOO_LONG_FOR_THIS_TURN
            "unsupported" -> Availability.UNSUPPORTED
            else -> throw IllegalStateException("the fixture names an availability no client knows: $value")
        }

    private fun roster(case: JsonObject): List<RosterServer> =
        case.getValue("roster").jsonArray.map { element ->
            val row = element.jsonObject
            RosterServer(
                id = row.text("id")!!,
                kind = row.text("kind")!!,
                modelIds = row.getValue("models").jsonArray.map { it.jsonPrimitive.content },
                defaultModel = row.text("default"),
            )
        }

    @Test
    fun every_client_routes_a_turn_the_same_way() {
        val cases = cases("turn-routing.jsonl")
        assertEquals("the shared turn routing fixture changed; update all three suites", 32, cases.size)
        cases.forEach { case ->
            val task = classifyTask(case.text("text")!!).task
            assertEquals(case.toString(), case.text("task"), routerTaskKey(task))
            val rules = decodeRoutingRules(case.text("rules_json")!!)
            assertEquals(case.toString(), case.text("rule_count")!!.toInt(), rules.size)
            val placement =
                routeTurn(
                    TurnRouting(
                        preference = routingPreferenceFromStored(case.text("preference")),
                        automatic = case.getValue("automatic").jsonPrimitive.boolean,
                        task = task,
                        rules = rules,
                        roster = roster(case),
                        serverId = case.text("server_id"),
                        model = case.text("model"),
                        lastUsedModel = case.text("last_used_model"),
                        onDeviceModel = case.text("on_device_model"),
                        onDeviceAvailability = availability(case.text("availability")!!),
                    ),
                )
            when (placement) {
                is Placement.Run -> {
                    assertEquals(case.toString(), case.text("run"), placement.candidate.serverId)
                    assertEquals(case.toString(), case.text("run_model"), placement.candidate.model)
                    assertEquals(
                        case.toString(),
                        case.text("moved_because"),
                        placement.movedBecause?.let { routingRefusalKey(it) },
                    )
                }
                is Placement.Refuse ->
                    assertEquals(case.toString(), case.text("refuse"), routingRefusalKey(placement.reason))
            }
        }
    }

    @Test
    fun every_client_classifies_a_draft_the_same_way() {
        val cases = cases("task-classification.jsonl")
        assertEquals("the shared task classification fixture changed; update all three suites", 16, cases.size)
        cases.forEach { case ->
            val classification = classifyTask(case.text("text")!!)
            assertEquals(case.toString(), case.text("task"), routerTaskKey(classification.task))
            assertEquals(case.toString(), case.text("confidence"), taskConfidenceKey(classification.confidence))
        }
    }
}
