package app.whelk.settings

import app.whelk.core.adapter.WhelkHubAdapter
import app.whelk.core.policy.policyInForce
import app.whelk.core.storage.ServerConfig
import app.whelk.core.storage.ServerKind
import app.whelk.ui.settingsServersState
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.long
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.whelk_core.TrustedRoot
import uniffi.whelk_core.unmanagedPolicy
import java.io.File

class ManagedPolicyGatesTest {
    private val fixture =
        File("../../WhelkKit/Tests/WhelkKitTests/Fixtures/wire/managed-policy.json").let { file ->
            assertTrue("shared managed-policy fixture not found at ${file.absolutePath}", file.exists())
            Json.parseToJsonElement(file.readText()).jsonObject
        }

    private val inForce =
        policyInForce(
            rosterJson = null,
            storedEnvelope = fixture["signed"]!!.jsonPrimitive.content,
            nowSeconds = fixture["now"]!!.jsonPrimitive.long,
            roots =
                fixture["roots"]!!.jsonArray.map {
                    TrustedRoot(
                        kid = it.jsonObject["kid"]!!.jsonPrimitive.content,
                        publicKeyHex = it.jsonObject["public_key_hex"]!!.jsonPrimitive.content,
                    )
                },
        )

    private val policy = inForce.effective
    private val managed = inForce.managed!!.policy

    private val anthropic =
        ServerConfig(name = "Claude", baseUrl = "https://api.anthropic.com", kind = ServerKind.ANTHROPIC)
    private val local = ServerConfig(name = "Studio", baseUrl = "http://10.0.0.2:1234", kind = ServerKind.OPENAI_COMPAT)

    private val hosted =
        ServerConfig(name = "OpenAI", baseUrl = "https://api.openai.com/v1", kind = ServerKind.OPENAI_COMPAT)

    private fun connector(id: String) =
        WhelkHubAdapter.ConnectorInfo(id = id, displayName = id, badged = false, enabled = false, auth = "none")

    @Test
    fun `the managed server lock blocks an add, an edit and a removal`() {
        assertFalse(serverListOpen(managed))
        assertFalse(serverSaveAllowed(managed, policy, local))
        assertFalse(settingsServersState(listOf(local), canEditServers = !policy.lockServers).canAddServer)
        assertTrue(serverListOpen(null))
        assertTrue(serverSaveAllowed(null, unmanagedPolicy(), local))
    }

    @Test
    fun `the cloud kill switch refuses an Anthropic server and keeps a local one`() {
        assertTrue(cloudRefuses(policy, anthropic))
        assertFalse(cloudRefuses(policy, local))
        assertEquals(listOf(local), serversAllowedBy(policy, listOf(anthropic, local)))
        val unlocked = managed.copy(lockServers = false)
        assertFalse(serverSaveAllowed(unlocked, policy, anthropic))
        assertTrue(serverSaveAllowed(unlocked, policy, local))
        assertFalse(cloudRefuses(unmanagedPolicy(), anthropic))
    }

    @Test
    fun `the cloud kill switch refuses an OpenAI-compatible server at a cloud host`() {
        assertTrue(cloudRefuses(policy, hosted))
        assertEquals(listOf(local), serversAllowedBy(policy, listOf(hosted, local)))
        assertFalse(serverSaveAllowed(managed.copy(lockServers = false), policy, hosted))
        assertFalse(cloudRefuses(unmanagedPolicy(), hosted))
    }

    @Test
    fun `the connector allowlist filters the catalog`() {
        val catalog = listOf(connector("github"), connector("web_fetch"), connector("memory"))
        assertEquals(listOf("github"), allowedConnectors(policy, catalog).map { it.id })
        assertEquals(catalog, allowedConnectors(unmanagedPolicy(), catalog))
    }
}
