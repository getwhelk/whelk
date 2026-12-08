package app.whelk.core.discovery

import app.whelk.core.discovery.LocalServerDiscovery.Candidate
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class LocalServerDiscoveryTest {
    private class Recording(
        answers: List<String>,
    ) : LocalServerDiscovery.Probe {
        private val known = answers.toSet()
        val asked = mutableListOf<String>()

        override fun answers(url: String): Boolean {
            asked += url
            return url in known
        }
    }

    private class Answering(
        private val body: String?,
    ) : LocalServerDiscovery.Identity {
        val asked = mutableListOf<String>()

        override fun body(url: String): String? {
            asked += url
            return body
        }
    }

    private val silent = LocalServerDiscovery.Identity { null }

    @Test
    fun `a whelk server is found by its discovery record and offered first`() {
        val probe = Recording(listOf("http://gpu-box:1234/v1/models"))
        val identity = Answering("""{"whelk":"server","discovery":1}""")
        val found = LocalServerDiscovery.sweep("gpu-box", probe, identity)
        assertEquals(2, found.size)
        assertEquals(LocalServerDiscovery.KIND_WHELK_SERVER, found[0].kind)
        assertEquals("http://gpu-box:41235", found[0].baseUrl)
        assertEquals("Whelk Server (gpu-box:41235)", found[0].name)
        assertEquals(listOf("http://gpu-box:41235/.well-known/whelk"), identity.asked)
    }

    @Test
    fun `another server on the whelk port is not a whelk server`() {
        for (answer in listOf("<html>nginx</html>", """{"error":"unauthorized"}""")) {
            val found = LocalServerDiscovery.sweep("gpu-box", Recording(emptyList()), Answering(answer))
            assertTrue("$answer was taken for a Whelk Server", found.isEmpty())
        }
    }

    @Test
    fun `a quiet network offers nothing`() {
        val probe = Recording(emptyList())
        assertTrue(LocalServerDiscovery.sweep("gpu-box", probe, silent).isEmpty())
    }

    @Test
    fun `a listening server is offered`() {
        val probe = Recording(listOf("http://gpu-box:1234/v1/models"))
        val found = LocalServerDiscovery.sweep("gpu-box", probe, silent)
        assertEquals(1, found.size)
        assertEquals("lm_studio", found[0].kind)
        assertEquals("http://gpu-box:1234", found[0].baseUrl)
        assertEquals("LM Studio (gpu-box:1234)", found[0].name)
    }

    @Test
    fun `the offered url is a base`() {
        val probe = Recording(listOf("http://gpu-box:3000/api/models"))
        val found = LocalServerDiscovery.sweep("gpu-box", probe, silent)
        assertEquals(1, found.size)
        assertEquals("open_webui", found[0].kind)
        assertTrue("the API prefix reached the stored base URL", !found[0].baseUrl.contains("/api"))
    }

    @Test
    fun `a dead port is asked once`() {
        val probe = Recording(emptyList())
        LocalServerDiscovery.sweep("gpu-box", probe, silent)
        val contested = probe.asked.filter { it.contains(":8080") }
        assertEquals("8080 was asked more than once with nothing there: $contested", 1, contested.size)
        assertTrue(contested[0].endsWith("/models"))
    }

    @Test
    fun `llama cpp is named by its own route`() {
        val probe =
            Recording(listOf("http://gpu-box:8080/v1/models", "http://gpu-box:8080/props"))
        val found = LocalServerDiscovery.sweep("gpu-box", probe, silent).filter { it.baseUrl.endsWith(":8080") }
        assertEquals("one server, one candidate", 1, found.size)
        assertEquals("llama_cpp", found[0].kind)
    }

    @Test
    fun `silence on the contested port names mlx lm`() {
        val probe = Recording(listOf("http://gpu-box:8080/v1/models"))
        val found = LocalServerDiscovery.sweep("gpu-box", probe, silent).filter { it.baseUrl.endsWith(":8080") }
        assertEquals(1, found.size)
        assertEquals("mlx_lm", found[0].kind)
    }

    @Test
    fun `two servers are two candidates`() {
        val probe =
            Recording(listOf("http://gpu-box:1234/v1/models", "http://gpu-box:11434/v1/models"))
        val found: List<Candidate> = LocalServerDiscovery.sweep("gpu-box", probe, silent)
        assertEquals(2, found.size)
        val kinds = found.map { it.kind }
        assertTrue(kinds.contains("lm_studio"))
        assertTrue(kinds.contains("ollama"))
    }

    @Test
    fun `the ports come from the core`() {
        val probe = Recording(emptyList())
        LocalServerDiscovery.sweep("gpu-box", probe, silent)
        val asked =
            probe.asked.mapNotNull {
                it
                    .removePrefix("http://")
                    .substringAfter(":", "")
                    .substringBefore("/")
                    .toIntOrNull()
            }
        val fromCore = uniffi.whelk_core.portProbes().map { it.port.toInt() }
        assertTrue("no port was parsed out of ${probe.asked}", asked.isNotEmpty())
        assertTrue("the core offered no ports at all", fromCore.isNotEmpty())
        assertEquals(fromCore.toSet(), asked.toSet())
    }
}
