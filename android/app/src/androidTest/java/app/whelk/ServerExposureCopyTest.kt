package app.whelk

import androidx.test.platform.app.InstrumentationRegistry
import app.whelk.core.security.isRisky
import app.whelk.core.security.warning
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.whelk_core.ServerExposure

class ServerExposureCopyTest {
    private val context = InstrumentationRegistry.getInstrumentation().targetContext

    private val expected =
        mapOf(
            ServerExposure.EXPOSED to
                "Whelk won't send to this server. It is reached over plain HTTP on a public " +
                "address, so everything sent (prompts, tool output, any API key) would travel " +
                "unencrypted, on a link that also runs code on that host. Use HTTPS, or reach " +
                "it over a VPN, Tailscale or your LAN instead.",
            ServerExposure.AMBIGUOUS_HOST to
                "Whelk won't send to this server. The address writes the host as a number, so " +
                "Whelk can't tell whether it stays on your network. Write the host in full, " +
                "like 192.168.1.50 or mac-studio.local, or use HTTPS.",
            ServerExposure.TUNNELED to
                "This server is reached through a public tunnel service, which decrypts " +
                "everything on its way through. Prompts, tool output and any API key are " +
                "readable by that service. Tailscale or a VPN reaches the same machine " +
                "without a third party in the path.",
        )

    @Test
    fun every_spoken_exposure_has_a_sentence() {
        val spoken = listOf(ServerExposure.EXPOSED, ServerExposure.AMBIGUOUS_HOST, ServerExposure.TUNNELED)
        spoken.forEach { exposure ->
            val warning = exposure.warning(context)
            assertNotNull("$exposure has no sentence", warning)
            assertEquals(expected.getValue(exposure), warning)
        }
    }

    @Test
    fun the_ordinary_setup_says_nothing() {
        val quiet = listOf(ServerExposure.LOOPBACK, ServerExposure.PRIVATE_NETWORK, ServerExposure.ENCRYPTED)
        quiet.forEach { exposure ->
            assertNull("$exposure warns about an ordinary setup", exposure.warning(context))
        }
    }

    @Test
    fun a_tunnel_is_badged_rather_than_refused() {
        assertFalse(ServerExposure.TUNNELED.isRisky)
        val warning = ServerExposure.TUNNELED.warning(context)!!
        assertFalse(
            "the tunnel copy reads as a refusal: $warning",
            warning.contains("won't send") || warning.contains("will not send"),
        )
        assertTrue(ServerExposure.EXPOSED.warning(context)!!.contains("won't send"))
        assertTrue(ServerExposure.AMBIGUOUS_HOST.warning(context)!!.contains("won't send"))
    }
}
