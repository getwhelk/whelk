package app.whelk.core.security

import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.whelk_core.ServerExposure
import uniffi.whelk_core.serverExposure
import java.io.File

class ServerExposureTest {
    @Test
    fun `RFC 1918 addresses are private, the case the XML config silently blocked`() {
        listOf(
            "http://192.168.1.50:1234",
            "http://192.168.0.1:1234",
            "http://10.0.0.5:11434",
            "http://10.255.255.254:1234",
            "http://172.16.0.1:8080",
            "http://172.31.255.254:8080",
        ).forEach {
            assertEquals("$it must be reachable over plain HTTP", ServerExposure.PRIVATE_NETWORK, serverExposure(it))
            assertFalse(serverExposure(it).isRisky)
        }
    }

    @Test
    fun `the Tailscale CGNAT range is private`() {
        assertEquals(ServerExposure.PRIVATE_NETWORK, serverExposure("http://100.64.0.1:1234"))
        assertEquals(ServerExposure.PRIVATE_NETWORK, serverExposure("http://100.127.255.254:1234"))
    }

    @Test
    fun `addresses just outside the private blocks are public`() {
        listOf(
            "http://172.15.0.1:8080",
            "http://172.32.0.1:8080",
            "http://100.63.0.1:1234",
            "http://100.128.0.1:1234",
            "http://11.0.0.1:1234",
            "http://192.167.1.1:1234",
        ).forEach {
            assertEquals("$it should be treated as public", ServerExposure.EXPOSED, serverExposure(it))
        }
    }

    @Test
    fun `loopback never leaves the device`() {
        assertEquals(ServerExposure.LOOPBACK, serverExposure("http://127.0.0.1:1234"))
        assertEquals(ServerExposure.LOOPBACK, serverExposure("http://localhost:1234"))
        assertEquals(ServerExposure.PRIVATE_NETWORK, serverExposure("http://10.0.2.2:41234"))
    }

    @Test
    fun `mDNS, tailnet and bare LAN names are private`() {
        listOf(
            "http://mac-studio.local:1234",
            "http://gpu-box.ts.net:1234",
            "http://box.lan:1234",
            "http://server.home:1234",
            "http://nas.internal:1234",
            "http://gpu-box:1234",
        ).forEach {
            assertEquals("$it should be private", ServerExposure.PRIVATE_NETWORK, serverExposure(it))
        }
    }

    @Test
    fun `IPv6 unique-local and link-local are private`() {
        assertEquals(ServerExposure.PRIVATE_NETWORK, serverExposure("http://[fd00::1]:1234"))
        assertEquals(ServerExposure.PRIVATE_NETWORK, serverExposure("http://[fe80::1]:1234"))
        assertEquals(ServerExposure.LOOPBACK, serverExposure("http://[::1]:1234"))
    }

    @Test
    fun `plain HTTP to a public host is risky`() {
        val exposure = serverExposure("http://api.example.com/v1")
        assertEquals(ServerExposure.EXPOSED, exposure)
        assertTrue(exposure.isRisky)
    }

    @Test
    fun `HTTPS is fine wherever the host lives`() {
        assertEquals(ServerExposure.ENCRYPTED, serverExposure("https://api.anthropic.com"))
        assertEquals(ServerExposure.ENCRYPTED, serverExposure("https://192.168.1.50:1234"))
        assertFalse(serverExposure("https://api.example.com").isRisky)
    }

    @Test
    fun `an unclassifiable URL is treated as private`() {
        assertEquals(ServerExposure.PRIVATE_NETWORK, serverExposure(""))
        assertEquals(ServerExposure.PRIVATE_NETWORK, serverExposure("not a url"))
    }

    @Test
    fun `a non-canonical dotted quad is not treated as a private address`() {
        assertEquals(ServerExposure.AMBIGUOUS_HOST, serverExposure("http://010.0.0.1:1234"))
        assertTrue(serverExposure("http://010.0.0.1:1234").isRisky)
    }

    @Test
    fun `a host written as a number is refused rather than read as a LAN name`() {
        listOf(
            "http://16843009:4096",
            "http://0x01010101:4096",
            "http://1.2.3.4.5:4096",
        ).forEach {
            assertEquals("$it must not classify as a LAN name", ServerExposure.AMBIGUOUS_HOST, serverExposure(it))
            assertTrue("$it must be refused", serverExposure(it).isRisky)
        }
    }

    @Test
    fun `HTTPS to a numeric host is still encrypted`() {
        assertEquals(ServerExposure.ENCRYPTED, serverExposure("https://16843009:4096"))
    }

    @Test
    fun `shared fixtures classify the same on both platforms`() {
        val file = File("../../WhelkKit/Tests/WhelkKitTests/Fixtures/security/server-exposure.jsonl")
        assertTrue("missing shared exposure fixtures at ${file.absolutePath}", file.exists())
        val lines = file.readLines().filter { it.isNotBlank() }
        assertEquals(34, lines.size)
        val json = Json { ignoreUnknownKeys = true }
        lines.forEach { line ->
            val sample = json.decodeFromString<ExposureSample>(line)
            val expected =
                when (sample.exposure) {
                    "loopback" -> ServerExposure.LOOPBACK
                    "private" -> ServerExposure.PRIVATE_NETWORK
                    "encrypted" -> ServerExposure.ENCRYPTED
                    "exposed" -> ServerExposure.EXPOSED
                    "ambiguous" -> ServerExposure.AMBIGUOUS_HOST
                    "tunneled" -> ServerExposure.TUNNELED
                    else -> error("unknown exposure tag ${sample.exposure}")
                }
            assertEquals("${sample.url} (${sample.note})", expected, serverExposure(sample.url))
        }
    }

    @Serializable
    private data class ExposureSample(
        val url: String,
        val exposure: String,
        val note: String,
    )
}
