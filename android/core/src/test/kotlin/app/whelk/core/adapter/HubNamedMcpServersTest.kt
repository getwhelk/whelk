package app.whelk.core.adapter

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.boolean
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File

class HubNamedMcpServersTest {
    private val fixture =
        File("../../WhelkKit/Tests/WhelkKitTests/Fixtures/wire/mcp-servers.json").let { file ->
            assertTrue("shared mcp-servers fixture not found at ${file.absolutePath}", file.exists())
            Json.parseToJsonElement(file.readText()).jsonObject
        }

    @Test
    fun `the listing and the picked names match the shared fixture`() {
        val parsed = WhelkHubAdapter.parseNamedMcpServers(fixture["listing"]!!.toString())!!
        val expected =
            fixture["parsed"]!!.jsonArray.map {
                val row = it.jsonObject
                WhelkHubAdapter.NamedMcpServer(
                    name = row["name"]!!.jsonPrimitive.content,
                    healthy = row["healthy"]!!.jsonPrimitive.boolean,
                    problem = row["problem"]?.jsonPrimitive?.contentOrNull,
                )
            }
        assertEquals(expected, parsed)
        val picked = fixture["picked"]!!.jsonArray.map { it.jsonPrimitive.content }.toSet()
        val sent = WhelkHubAdapter.pickedMcpServers(parsed, picked)
        assertEquals(fixture["mcp_servers"]!!.jsonArray.map { it.jsonPrimitive.content }, sent)
        val body =
            Json
                .parseToJsonElement(sessionBody("/w", "", "m", null, sent))
                .jsonObject
        assertEquals(fixture["mcp_servers"], body["mcp_servers"])
    }

    @Test
    fun `a session that names no MCP server sends no key`() {
        val body =
            Json
                .parseToJsonElement(sessionBody("/w", "", "m", null, emptyList()))
                .jsonObject
        assertFalse(body.containsKey("mcp_servers"))
    }

    @Test
    fun `an unreadable list is refused rather than read as empty`() {
        assertNull(WhelkHubAdapter.parseNamedMcpServers("{}"))
        assertNull(
            WhelkHubAdapter.parseNamedMcpServers(
                """{"servers":[{"healthy":true}]}""",
            ),
        )
    }
}
