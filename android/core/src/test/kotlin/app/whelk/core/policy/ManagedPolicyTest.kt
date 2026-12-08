package app.whelk.core.policy

import android.content.ContextWrapper
import app.whelk.core.adapter.WhelkHubAdapter
import app.whelk.core.storage.Conversation
import app.whelk.core.storage.ConversationStore
import app.whelk.core.storage.TestStrings
import app.whelk.core.storage.WhelkRecord
import app.whelk.core.storage.testSeed
import com.sun.net.httpserver.HttpServer
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.boolean
import kotlinx.serialization.json.int
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.long
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.whelk_core.ApprovalRung
import uniffi.whelk_core.ManagedPolicyStatus
import uniffi.whelk_core.TeamPolicy
import uniffi.whelk_core.TrustedRoot
import uniffi.whelk_core.approvalRungFromWire
import uniffi.whelk_core.encodePolicy
import uniffi.whelk_core.managedPolicyAfter
import uniffi.whelk_core.unmanagedPolicy
import uniffi.whelk_core.verifyManagedPolicy
import java.io.File
import java.net.InetSocketAddress

class ManagedPolicyTest {
    private val fixture: JsonObject =
        File("../../WhelkKit/Tests/WhelkKitTests/Fixtures/wire/managed-policy.json").let { file ->
            assertTrue("shared managed-policy fixture not found at ${file.absolutePath}", file.exists())
            Json.parseToJsonElement(file.readText()).jsonObject
        }

    private val roots =
        fixture["roots"]!!.jsonArray.map {
            TrustedRoot(
                kid = it.jsonObject["kid"]!!.jsonPrimitive.content,
                publicKeyHex = it.jsonObject["public_key_hex"]!!.jsonPrimitive.content,
            )
        }

    private val now = fixture["now"]!!.jsonPrimitive.long

    private fun text(key: String) = fixture[key]!!.jsonPrimitive.content

    private fun serve(
        status: Int,
        body: String,
        block: suspend (WhelkHubAdapter, List<String>) -> Unit,
    ) {
        val seen = mutableListOf<String>()
        val server = HttpServer.create(InetSocketAddress("127.0.0.1", 0), 0)
        server.createContext("/") { exchange ->
            seen +=
                "${exchange.requestMethod} ${exchange.requestURI.path} ${exchange.requestHeaders.getFirst(
                    "Authorization",
                )}"
            val bytes = body.encodeToByteArray()
            exchange.sendResponseHeaders(status, if (bytes.isEmpty()) -1 else bytes.size.toLong())
            exchange.responseBody.use { it.write(bytes) }
        }
        server.start()
        try {
            val adapter =
                WhelkHubAdapter(
                    context = ContextWrapper(null),
                    baseUrl = "http://127.0.0.1:${server.address.port}",
                    bearerToken = "lease",
                )
            runBlocking { block(adapter, seen) }
        } finally {
            server.stop(0)
        }
    }

    @Test
    fun `the signed policy verifies and decodes to the fixture policy`() {
        val status = verifyManagedPolicy(text("signed"), now, roots)
        val managed = (status as ManagedPolicyStatus.Valid).managed
        val expected = fixture["policy"]!!.jsonObject
        assertEquals(text("org"), managed.org)
        assertEquals(fixture["iat"]!!.jsonPrimitive.long, managed.iat)
        assertEquals(fixture["exp"]!!.jsonPrimitive.long, managed.exp)
        assertEquals(expected["lock_servers"]!!.jsonPrimitive.boolean, managed.policy.lockServers)
        assertEquals(expected["allow_cloud"]!!.jsonPrimitive.boolean, managed.policy.allowCloud)
        assertEquals(
            expected["connector_allowlist"]!!.jsonArray.map { it.jsonPrimitive.content },
            managed.policy.connectorAllowlist,
        )
        assertEquals(
            approvalRungFromWire(expected["autonomy_ceiling"]!!.jsonPrimitive.content),
            managed.policy.autonomyCeiling,
        )
        assertEquals(expected["retention_days"]!!.jsonPrimitive.int.toUInt(), managed.policy.retentionDays)
        assertEquals(text("org"), managed.policy.setBy)
    }

    @Test
    fun `each bad form is refused`() {
        listOf("tampered", "wrong_key", "expired", "another_org", "not_a_policy").forEach { key ->
            assertTrue(key, verifyManagedPolicy(text(key), now, roots) is ManagedPolicyStatus.Invalid)
        }
    }

    @Test
    fun `a refused or older answer keeps the last good policy`() {
        val signed = text("signed")
        assertEquals(signed, managedPolicyAfter(signed, text("tampered"), now, roots))
        assertEquals(signed, managedPolicyAfter(signed, text("older"), now, roots))
        assertEquals(signed, managedPolicyAfter(signed, null, now, roots))
        assertEquals(signed, managedPolicyAfter(null, signed, now, roots))
    }

    @Test
    fun `the effective policy adds the managed controls to the roster`() {
        val roster =
            encodePolicy(TeamPolicy(setBy = "Sam", lockServers = false, allowCloud = true, connectorAllowlist = null))
        val inForce = policyInForce(roster, text("signed"), now, roots)
        assertTrue(inForce.effective.lockServers)
        assertFalse(inForce.effective.allowCloud)
        assertEquals(listOf("github"), inForce.effective.connectorAllowlist)
        assertEquals(ApprovalRung.WRITES, inForce.effective.autonomyCeiling)
        assertEquals(30u, inForce.effective.retentionDays)
        assertEquals(text("org"), inForce.effective.setBy)
        assertEquals(text("org"), inForce.managed?.org)
    }

    @Test
    fun `a roster alone keeps only its lock and connector list`() {
        val roster =
            encodePolicy(
                TeamPolicy(
                    setBy = "Sam",
                    lockServers = true,
                    allowCloud = false,
                    connectorAllowlist = listOf("github"),
                    autonomyCeiling = ApprovalRung.EVERY_ACTION,
                    retentionDays = 1u,
                ),
            )
        val inForce = policyInForce(roster, null, now, roots)
        assertNull(inForce.managed)
        assertTrue(inForce.effective.lockServers)
        assertTrue(inForce.effective.allowCloud)
        assertEquals(listOf("github"), inForce.effective.connectorAllowlist)
        assertNull(inForce.effective.autonomyCeiling)
        assertNull(inForce.effective.retentionDays)
    }

    @Test
    fun `a 404 from the server keeps the app unmanaged as before`() =
        serve(404, "") { hub, seen ->
            assertNull(hub.enterprisePolicy())
            assertEquals(listOf("GET /enterprise/policy Bearer lease"), seen)
            val stored = adoptManagedPolicy(null, listOf(hub), now, roots)
            assertNull(stored)
            assertEquals(unmanagedPolicy(), policyInForce(null, stored, now, roots).effective)
        }

    @Test
    fun `a tampered answer keeps the last good policy`() =
        serve(200, text("tampered")) { hub, _ ->
            val stored = adoptManagedPolicy(text("signed"), listOf(hub), now, roots)
            assertEquals(text("signed"), stored)
            assertTrue(policyInForce(null, stored, now, roots).effective.lockServers)
        }

    @Test
    fun `a signed answer is adopted`() =
        serve(200, text("signed")) { hub, _ ->
            assertEquals(text("signed"), adoptManagedPolicy(null, listOf(hub), now, roots))
        }

    @Test
    fun `an unreachable server keeps the stored policy`() =
        runBlocking {
            val hub = WhelkHubAdapter(ContextWrapper(null), "http://127.0.0.1:9", "lease")
            assertNull(hub.enterprisePolicy())
            assertEquals(text("signed"), adoptManagedPolicy(text("signed"), listOf(hub), now, roots))
        }

    @Test
    fun `retention prunes an old conversation and keeps a new one`() {
        val record = WhelkRecord.inMemory(testSeed)
        try {
            val store = ConversationStore(record, TestStrings)
            val nowMillis = now * 1000
            val day = 86_400_000L
            runBlocking {
                store.create(Conversation(id = "old", title = "old", createdAt = 0, updatedAt = nowMillis - 31 * day))
                store.create(Conversation(id = "new", title = "new", createdAt = 0, updatedAt = nowMillis - day))
                val policy = policyInForce(null, text("signed"), now, roots).effective
                assertEquals(listOf("old"), pruneForRetention(policy, store, nowMillis))
                assertEquals(listOf("new"), store.all().map { it.id })
                assertEquals(emptyList<String>(), pruneForRetention(unmanagedPolicy(), store, nowMillis))
            }
        } finally {
            record.close()
        }
    }
}
