package app.whelk.ui.chat

import android.content.res.Resources
import app.whelk.core.adapter.AdapterError
import app.whelk.core.adapter.AdapterException
import app.whelk.core.adapter.WhelkHubAdapter
import app.whelk.core.event.ErrorReason
import app.whelk.core.event.SessionError
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.IOException
import java.net.ConnectException
import java.net.NoRouteToHostException
import java.net.SocketException
import java.net.SocketTimeoutException
import java.net.UnknownHostException

class ArmFailureCopyTest {
    private val address = "http://hub.local:41235"

    private fun copyFor(failure: Throwable) = ArmFailureCopy.of(failure, address)

    private val requested = mutableListOf<Int>()

    @Suppress("DEPRECATION")
    private val recordingResources: Resources =
        object : Resources(null, null, null) {
            override fun getString(id: Int): String {
                requested.add(id)
                return "sentence-$id"
            }

            override fun getString(
                id: Int,
                vararg formatArgs: Any?,
            ): String {
                requested.add(id)
                return "sentence-$id"
            }
        }

    @Test
    fun `each SSH and pi arm-failure reason renders its own sentence`() {
        val expected =
            linkedMapOf(
                ErrorReason.SSH_UNREACHABLE to app.whelk.R.string.reason_ssh_unreachable,
                ErrorReason.SSH_KEY_REJECTED to app.whelk.R.string.reason_ssh_key_rejected,
                ErrorReason.SSH_HOST_KEY_CHANGED to app.whelk.R.string.reason_ssh_host_key_changed,
                ErrorReason.PI_LAUNCH_FAILED to app.whelk.R.string.reason_pi_launch_failed,
                ErrorReason.SSH_CONNECTION_DROPPED to app.whelk.R.string.reason_ssh_connection_dropped,
            )
        for ((reason, resource) in expected) {
            requested.clear()
            val error = SessionError(message = "the writer's fallback sentence", messageKey = reason)
            val rendered = error.displayMessage(recordingResources)
            assertEquals("$reason must render its own sentence resource", listOf(resource), requested)
            assertEquals(
                "$reason rendered the fallback sentence instead of its own",
                "sentence-$resource",
                rendered,
            )
        }
    }

    @Test
    fun `a refused connection names the address and says nothing is listening`() {
        val copy = copyFor(ConnectException("refused"))
        assertEquals(app.whelk.core.R.string.agent_refused, copy.resource)
        assertEquals(listOf<Any>(address), copy.arguments)
    }

    @Test
    fun `each sentence carries the reason that a reader renders`() {
        assertEquals(ErrorReason.AGENT_REFUSED, copyFor(ConnectException("refused")).reason)
        assertEquals(mapOf("address" to address), copyFor(ConnectException("refused")).reasonArguments)
        assertEquals(ErrorReason.AGENT_UNKNOWN_HOST, copyFor(UnknownHostException("hub.local")).reason)
        assertEquals(
            mapOf("address" to address, "seconds" to WhelkHubAdapter.MINT_TIMEOUT_SECONDS.toString()),
            copyFor(SocketTimeoutException("timed out")).reasonArguments,
        )
        assertEquals(ErrorReason.SERVER_UNREACHABLE, copyFor(SocketException("connection reset")).reason)
        assertEquals(
            ErrorReason.AGENT_ANSWERED_WITHOUT_SESSION,
            copyFor(IllegalStateException("no session_id")).reason,
        )
    }

    @Test
    fun `a name that does not resolve gets its own sentence`() {
        val copy = copyFor(UnknownHostException("hub.local"))
        assertEquals(app.whelk.core.R.string.agent_unknown_host, copy.resource)
        assertEquals(listOf<Any>(address), copy.arguments)
    }

    @Test
    fun `a timeout names the address and the duration`() {
        val copy = copyFor(SocketTimeoutException("timed out"))
        assertEquals(app.whelk.core.R.string.agent_timed_out, copy.resource)
        assertEquals(
            listOf<Any>(address, WhelkHubAdapter.MINT_TIMEOUT_SECONDS),
            copy.arguments,
        )
    }

    @Test
    fun `an HTTP status means a hub really answered, so it answered badly`() {
        val copy = copyFor(AdapterException(AdapterError.Http(500, "boom")))
        assertEquals(app.whelk.core.R.string.agent_arm_failed, copy.resource)
    }

    @Test
    fun `any other adapter error falls back to the generic arm-failed copy`() {
        val copy = copyFor(AdapterException(AdapterError.CleartextToPublicHost))
        assertEquals(app.whelk.core.R.string.agent_arm_failed, copy.resource)
    }

    @Test
    fun `an unparseable address falls back to the generic arm-failed copy`() {
        val copy = copyFor(AdapterException(AdapterError.InvalidBaseUrl("not a url")))
        assertEquals(app.whelk.core.R.string.agent_arm_failed, copy.resource)
    }

    @Test
    fun `another transport failure does not claim the hub answered`() {
        val copy = copyFor(NoRouteToHostException("no route"))
        assertEquals(app.whelk.core.R.string.error_network_other, copy.resource)
        assertNotEquals(app.whelk.core.R.string.agent_arm_failed, copy.resource)
    }

    @Test
    fun `a reset mid-handshake is a transport failure, not a bad answer`() {
        val copy = copyFor(SocketException("connection reset"))
        assertEquals(app.whelk.core.R.string.error_network_other, copy.resource)
    }

    @Test
    fun `something that is not a transport failure means it answered badly`() {
        val copy = copyFor(IllegalStateException("no session_id"))
        assertEquals(app.whelk.core.R.string.agent_arm_failed, copy.resource)
    }

    @Test
    fun `the specific transport failures beat the generic branch`() {
        val generic = app.whelk.core.R.string.error_network_other
        listOf(
            ConnectException("refused"),
            UnknownHostException("hub.local"),
            SocketTimeoutException("timed out"),
        ).forEach { failure ->
            assertTrue(
                "${failure.javaClass.simpleName} must be an IOException for this " +
                    "test to be about ordering at all",
                failure is IOException,
            )
            assertNotEquals(
                "${failure.javaClass.simpleName} resolved to the generic sentence, " +
                    "so the generic branch is being reached first",
                generic,
                copyFor(failure).resource,
            )
        }
    }

    @Test
    fun `no branch returns a resource that cannot render`() {
        listOf<Throwable>(
            ConnectException("x"),
            UnknownHostException("x"),
            SocketTimeoutException("x"),
            AdapterException(AdapterError.Http(500, null)),
            NoRouteToHostException("x"),
            IllegalStateException("x"),
        ).forEach { failure ->
            val copy = copyFor(failure)
            assertNotEquals(
                "${failure.javaClass.simpleName} returned no resource",
                0,
                copy.resource,
            )
        }
    }
}
