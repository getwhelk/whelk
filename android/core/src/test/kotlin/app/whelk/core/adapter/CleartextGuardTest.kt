package app.whelk.core.adapter

import org.junit.Assert.assertEquals
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File

class CleartextGuardTest {
    @Test
    fun `a public host over plain HTTP is refused before anything is sent`() {
        val thrown =
            assertThrows(AdapterException::class.java) {
                HttpConnections.open("http://api.example.com/v1/models", "GET")
            }
        assertEquals(AdapterError.CleartextToPublicHost, thrown.error)
    }

    @Test
    fun `a host written as a number is refused before anything is sent`() {
        val thrown =
            assertThrows(AdapterException::class.java) {
                HttpConnections.open("http://16843009/v1/models", "GET")
            }
        assertEquals(AdapterError.AmbiguousHostLiteral, thrown.error)
    }

    @Test
    fun `HTTPS to a public host is allowed`() {
        val connection = HttpConnections.open("https://api.anthropic.com/v1/models", "GET")
        assertEquals("GET", connection.requestMethod)
    }

    @Test
    fun `a LAN address over plain HTTP is allowed`() {
        val connection = HttpConnections.open("http://192.168.1.50:1234/v1/models", "GET")
        assertEquals("GET", connection.requestMethod)
    }

    @Test
    fun `conversation content never touches a cache`() {
        val connection = HttpConnections.open("http://192.168.1.50:1234/v1/models", "GET")
        assertTrue("tenet 2: no caching of conversation content", !connection.useCaches)
    }

    @Test
    fun `no adapter opens a connection outside the guarded opener`() {
        val sources =
            File("src/main/kotlin/app/whelk/core")
                .walkTopDown()
                .filter { it.extension == "kt" }
                .toList()
        assertTrue("expected to find core sources to scan", sources.isNotEmpty())

        val offenders =
            sources
                .filter { it.name != "HttpConnections.kt" }
                .filter { it.readText().contains("openConnection()") }
                .map { it.name }

        assertEquals(
            "these open a connection directly and so skip the cleartext guard; " +
                "route them through HttpConnections.open",
            emptyList<String>(),
            offenders,
        )
    }
}
