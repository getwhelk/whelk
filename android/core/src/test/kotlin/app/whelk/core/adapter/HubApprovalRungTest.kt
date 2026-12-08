package app.whelk.core.adapter

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.whelk_core.ApprovalRung
import uniffi.whelk_core.approvalRungFromWire
import uniffi.whelk_core.approvalRungWire
import java.io.File

class HubApprovalRungTest {
    private val fixture =
        File("../../WhelkKit/Tests/WhelkKitTests/Fixtures/wire/approval-rungs.json").let { file ->
            assertTrue("shared approval-rungs fixture not found at ${file.absolutePath}", file.exists())
            Json.parseToJsonElement(file.readText()).jsonObject
        }

    @Test
    fun `the ladder matches the shared fixture`() {
        val rungs = fixture["rungs"]!!.jsonArray.map { it.jsonPrimitive.content }
        assertEquals(rungs, ApprovalRung.entries.map { approvalRungWire(it) })
        assertEquals(
            fixture["default"]!!.jsonPrimitive.content,
            approvalRungWire(ApprovalRung.LEAVES_WORKSPACE),
        )
        assertNull(approvalRungFromWire(fixture["unknown"]!!.jsonPrimitive.content))
        rungs.forEach { assertEquals(it, approvalRungFromWire(it)?.let { rung -> approvalRungWire(rung) }) }
    }

    @Test
    fun `a session sends the picked rung and no key when none is picked`() {
        val picked =
            Json
                .parseToJsonElement(
                    sessionBody(
                        "/w",
                        "",
                        "m",
                        null,
                        emptyList(),
                        ApprovalRung.NETWORK_ONLY,
                    ),
                ).jsonObject
        assertEquals("network_only", picked["policy"]!!.jsonPrimitive.content)
        val plain =
            Json.parseToJsonElement(sessionBody("/w", "", "m", null, emptyList())).jsonObject
        assertFalse(plain.containsKey("policy"))
    }
}
