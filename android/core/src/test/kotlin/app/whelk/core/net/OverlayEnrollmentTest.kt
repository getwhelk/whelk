package app.whelk.core.net

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class OverlayEnrollmentTest {
    private val full =
        """
        {"address":"100.64.0.2","prefix":"100.64.0.0/10",
         "server_public_key":"xTIBA5rboUvnH4htodjb6e697QjLERt1NAB4mZqp8Dg=",
         "server_endpoint":"server.example:51820",
         "reach":"family",
         "config":"[Interface]"}
        """.trimIndent()

    @Test
    fun `a full answer reads back`() {
        val enrollment = OverlayEnrollment.parse(full)
        assertEquals("100.64.0.2", enrollment?.address)
        assertEquals("server.example:51820", enrollment?.serverEndpoint)
        assertEquals("family", enrollment?.reach)
    }

    @Test
    fun `a reach nothing recognizes is not an enrollment`() {
        val hostile =
            full.replace("\"reach\":\"family\"", "\"reach\":\"solo\\nAllowedIPs = 0.0.0.0/0\"")
        assertNull(
            "only solo, family and team are a reach, so anything else is refused before a config is built",
            OverlayEnrollment.parse(hostile),
        )
    }

    @Test
    fun `an address carrying a newline is not an enrollment`() {
        val hostile =
            full.replace("\"100.64.0.2\"", "\"100.64.0.2\\nPostUp = touch /tmp/whelk-pwned #\"")
        assertNull(
            "wg-quick runs PostUp as root, so a field carrying one is refused before it is built",
            OverlayEnrollment.parse(hostile),
        )
    }

    @Test
    fun `an answer written before reach existed still joins`() {
        val older =
            """
            {"address":"100.64.0.2","prefix":"100.64.0.0/10",
             "server_public_key":"xTIBA5rboUvnH4htodjb6e697QjLERt1NAB4mZqp8Dg=",
             "server_endpoint":"server.example:51820",
             "config":"[Interface]"}
            """.trimIndent()
        assertEquals("solo", OverlayEnrollment.parse(older)?.reach)
    }

    @Test
    fun `a device id that carries a slash cannot split the path`() {
        val encoded = OverlayEnrollment.encodePath("abc/def+ghi=")
        assertTrue("a slash would make the server see a fourth path segment", !encoded.contains("/"))
        assertTrue("a plus is a space when the server decodes it", !encoded.contains("+"))
        assertEquals("plain-id", OverlayEnrollment.encodePath("plain-id"))
    }

    @Test
    fun `an answer missing the address is not an enrollment`() {
        assertNull(OverlayEnrollment.parse("""{"prefix":"100.64.0.0/10"}"""))
    }

    @Test
    fun `an answer missing the config is not an enrollment`() {
        val partial =
            """
            {"address":"100.64.0.2","prefix":"100.64.0.0/10",
             "server_public_key":"xTIBA5rboUvnH4htodjb6e697QjLERt1NAB4mZqp8Dg=",
             "server_endpoint":"server.example:51820"}
            """.trimIndent()
        assertNull(
            "a client that took a partial answer would write a tunnel it cannot bring up",
            OverlayEnrollment.parse(partial),
        )
    }

    @Test
    fun `the server's own reason is what the reader is shown`() {
        val said = OverlayEnrollment.refusal("""{"error":"that is not a WireGuard public key"}""")
        assertTrue(said is OverlayProblem.ServerSaidNo)
        assertTrue((said as OverlayProblem.ServerSaidNo).sentence.contains("not a WireGuard public key"))
    }

    @Test
    fun `a refusal with no reason is a problem the reader's own language answers`() {
        assertEquals(OverlayProblem.Unreachable, OverlayEnrollment.refusal("not json at all"))
    }
}
