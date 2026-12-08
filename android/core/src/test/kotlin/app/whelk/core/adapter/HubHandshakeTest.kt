package app.whelk.core.adapter

import app.whelk.core.event.ErrorCode
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.boolean
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.int
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File

class HubHandshakeTest {
    @Test
    fun `expected protocol matches the shared fixture`() {
        val file = File("../../WhelkKit/Tests/WhelkKitTests/Fixtures/wire/protocol.json")
        assertTrue(
            "shared protocol fixture not found at ${file.absolutePath} — every client " +
                "must pin to the same file or the coupling is only asserted, not enforced",
            file.exists(),
        )
        val pinned =
            Json
                .parseToJsonElement(file.readText())
                .jsonObject["protocol"]!!
                .jsonPrimitive
                .content
                .toInt()
        assertEquals(pinned, WhelkHubAdapter.EXPECTED_PROTOCOL)
    }

    @Test
    fun `seat retry decision matches the shared fixture`() {
        val file = File("../../WhelkKit/Tests/WhelkKitTests/Fixtures/wire/seat-retry.json")
        assertTrue(
            "shared seat-retry fixture not found at ${file.absolutePath} — every client " +
                "must pin to the same file or the coupling is only asserted, not enforced",
            file.exists(),
        )
        val cases =
            Json
                .parseToJsonElement(file.readText())
                .jsonObject["cases"]!!
                .jsonArray
        assertEquals("seat-retry fixture case count drifted", 11, cases.size)
        for (case in cases) {
            val obj = case.jsonObject
            val name = obj["name"]?.jsonPrimitive?.contentOrNull ?: "?"
            val status = obj["status"]!!.jsonPrimitive.int
            val lease = obj["lease"]?.jsonPrimitive?.contentOrNull
            val member = obj["member"]?.jsonPrimitive?.contentOrNull
            val isRefusal = obj["is_refusal"]!!.jsonPrimitive.boolean
            val hasOther = obj["has_other"]!!.jsonPrimitive.boolean
            assertEquals("isRefusal disagrees for $name", isRefusal, WhelkHubAdapter.isRefusal(status))
            assertEquals(
                "hasOtherCredential disagrees for $name",
                hasOther,
                WhelkHubAdapter.retryBearer(401, lease, member) != null,
            )
        }
    }

    @Test
    fun `each direction has its own sentence`() {
        val ids =
            setOf(
                app.whelk.core.R.string.error_protocol_hub_unknown,
                app.whelk.core.R.string.error_protocol_hub_behind,
                app.whelk.core.R.string.error_protocol_app_behind,
            )
        assertEquals("each direction needs its own sentence", 3, ids.size)
    }

    @Test
    fun `a mismatch reports the network code, not a decode failure`() {
        val error = AdapterError.ProtocolMismatch(address = "hub.local:41235", hub = 2, client = 1)
        assertEquals(ErrorCode.NETWORK, error.errorCode)
    }

    @Test
    fun `the raw detail names both numbers`() {
        val error = AdapterError.ProtocolMismatch(address = "hub.local:41235", hub = 2, client = 1)
        val detail = error.underlyingDescription
        assertTrue(detail, detail.contains("protocol 2"))
        assertTrue(detail, detail.contains("client speaks 1"))
    }

    @Test
    fun `a hub with no protocol field reads as none rather than as compatible`() {
        val error = AdapterError.ProtocolMismatch(address = "hub.local:41235", hub = null, client = 1)
        assertTrue(error.underlyingDescription.contains("protocol none"))
    }
}
