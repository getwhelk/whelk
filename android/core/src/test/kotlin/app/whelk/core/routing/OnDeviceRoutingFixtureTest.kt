package app.whelk.core.routing

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.boolean
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.whelk_core.Availability
import uniffi.whelk_core.Placement
import uniffi.whelk_core.RoutingCandidate
import uniffi.whelk_core.placePreferredTurn
import uniffi.whelk_core.routingRefusalKey
import java.io.File

class OnDeviceRoutingFixtureTest {
    private val cases =
        File("../../WhelkKit/Tests/WhelkKitTests/Fixtures/wire/on-device-routing.jsonl")
            .readLines()
            .filter { it.isNotEmpty() }
            .map { Json.parseToJsonElement(it).jsonObject }

    private fun candidate(value: JsonElement?): RoutingCandidate? =
        (value as? JsonObject)?.let {
            RoutingCandidate(
                serverId = it.getValue("server_id").jsonPrimitive.content,
                model = it.getValue("model").jsonPrimitive.content,
                onDevice = it.getValue("on_device").jsonPrimitive.boolean,
            )
        }

    private fun availability(value: String): Availability =
        when (value) {
            "available" -> Availability.AVAILABLE
            "not_downloaded" -> Availability.NOT_DOWNLOADED
            "too_long" -> Availability.TOO_LONG_FOR_THIS_TURN
            "unsupported" -> Availability.UNSUPPORTED
            else -> throw IllegalStateException("the fixture names an availability no client knows: $value")
        }

    private fun JsonObject.text(key: String): String? = (get(key) ?: JsonNull).jsonPrimitive.contentOrNull

    @Test
    fun every_client_places_a_turn_the_same_way_for_each_preference() {
        assertEquals("the shared routing fixture changed; update all three suites", 10, cases.size)
        cases.forEach { case ->
            val placement =
                placePreferredTurn(
                    selected = candidate(case["selected"]),
                    onDevice = candidate(case["on_device"]),
                    onDeviceAvailability = availability(case.getValue("availability").jsonPrimitive.content),
                    automaticFallback = candidate(case["fallback"]),
                    stayOnDevice = case.getValue("stay_on_device").jsonPrimitive.boolean,
                )
            when (placement) {
                is Placement.Run -> {
                    assertEquals(case.toString(), case.text("run"), placement.candidate.serverId)
                    assertEquals(case.toString(), case.text("model"), placement.candidate.model)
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
}
