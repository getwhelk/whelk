package app.whelk.core.chat

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.intOrNull
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.whelk_core.retryPlan
import java.io.File

class RetryPlanFixtureTest {
    private val cases =
        File("../../WhelkKit/Tests/WhelkKitTests/Fixtures/wire/retry-plans.jsonl")
            .readLines()
            .filter { it.isNotEmpty() }
            .map { Json.parseToJsonElement(it).jsonObject }

    @Test
    fun a_retry_request_always_ends_on_a_user_turn() {
        assertEquals("the shared retry-plan fixture changed; update all three suites", 5, cases.size)
        cases.forEach { case ->
            val roles = case.getValue("roles").jsonArray.map { it.jsonPrimitive.content }
            val plan = retryPlan(roles)
            assertEquals(case.toString(), case.getValue("keep").jsonPrimitive.intOrNull, plan?.keep?.toInt())
            assertEquals(
                case.toString(),
                case.getValue("supersedes").jsonPrimitive.intOrNull,
                plan?.supersedes?.toInt(),
            )
            plan?.let { assertEquals(case.toString(), "user", roles[it.keep.toInt() - 1]) }
        }
    }
}
