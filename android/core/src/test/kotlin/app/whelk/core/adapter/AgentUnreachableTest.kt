package app.whelk.core.adapter

import app.whelk.core.event.ErrorReason
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.IOException
import java.net.ConnectException
import java.net.NoRouteToHostException
import java.net.SocketTimeoutException
import java.net.UnknownHostException

class AgentUnreachableTest {
    private val address = "http://gpu-box:41234"
    private val seconds = 20

    private fun classify(failure: Throwable) = AgentUnreachableClassifier.classify(failure, address, seconds)

    @Test
    fun `each transport failure is told apart`() {
        assertEquals(
            AdapterError.AgentUnreachable.Cause.REFUSED,
            classify(ConnectException("refused"))?.cause,
        )
        assertEquals(
            AdapterError.AgentUnreachable.Cause.NO_NETWORK,
            classify(NoRouteToHostException("no route"))?.cause,
        )
        assertEquals(
            AdapterError.AgentUnreachable.Cause.UNKNOWN_HOST,
            classify(UnknownHostException("gpu-box"))?.cause,
        )
        assertEquals(
            AdapterError.AgentUnreachable.Cause.TIMED_OUT,
            classify(SocketTimeoutException("timeout"))?.cause,
        )
    }

    @Test
    fun `a failure that is not reachability is not classified as unreachable`() {
        assertNull(classify(IOException("something else")))
        assertNull(classify(IllegalStateException("not a transport failure")))
    }

    @Test
    fun `each cause carries the reason a reader re-renders from`() {
        val expected =
            mapOf(
                AdapterError.AgentUnreachable.Cause.REFUSED to ErrorReason.AGENT_REFUSED,
                AdapterError.AgentUnreachable.Cause.UNKNOWN_HOST to ErrorReason.AGENT_UNKNOWN_HOST,
                AdapterError.AgentUnreachable.Cause.TIMED_OUT to ErrorReason.AGENT_TIMED_OUT,
                AdapterError.AgentUnreachable.Cause.NO_NETWORK to ErrorReason.AGENT_NO_NETWORK,
            )
        for ((cause, reason) in expected) {
            assertEquals(
                "wrong reason for $cause",
                reason,
                AdapterError.AgentUnreachable(address, seconds, cause).reason,
            )
        }
    }

    @Test
    fun `the seconds ride only the timeout`() {
        assertEquals(
            mapOf("address" to address, "seconds" to "20"),
            AdapterError
                .AgentUnreachable(address, seconds, AdapterError.AgentUnreachable.Cause.TIMED_OUT)
                .messageArguments,
        )
        val immediate =
            listOf(
                AdapterError.AgentUnreachable.Cause.REFUSED,
                AdapterError.AgentUnreachable.Cause.UNKNOWN_HOST,
                AdapterError.AgentUnreachable.Cause.NO_NETWORK,
            )
        for (cause in immediate) {
            assertEquals(
                "seconds leaked into $cause",
                mapOf("address" to address),
                AdapterError.AgentUnreachable(address, seconds, cause).messageArguments,
            )
        }
    }

    @Test
    fun `the other adapter errors carry reasons too`() {
        assertEquals(ErrorReason.API_KEY_REJECTED, AdapterError.Http(401, null).reason)
        assertEquals(ErrorReason.NO_CHAT_ENDPOINT, AdapterError.Http(404, null).reason)
        assertEquals(ErrorReason.SERVER_ERROR_STATUS, AdapterError.Http(503, null).reason)
        assertEquals(ErrorReason.INVALID_BASE_URL, AdapterError.InvalidBaseUrl("nonsense").reason)
        assertEquals(ErrorReason.NOT_A_CHAT_STREAM, AdapterError.NotSpeakingSse.reason)
        assertEquals(
            ErrorReason.CLEARTEXT_TO_PUBLIC_HOST,
            AdapterError.CleartextToPublicHost.reason,
        )
        assertEquals(ErrorReason.RATE_LIMITED, AdapterError.RateLimited(null).reason)
        assertEquals(ErrorReason.RATE_LIMITED_UNTIL, AdapterError.RateLimited(1_700_000_000).reason)
    }

    @Test
    fun `a status rides only the sentence that names one`() {
        assertEquals(mapOf("status" to "503"), AdapterError.Http(503, null).messageArguments)
        assertEquals(emptyMap<String, String>(), AdapterError.Http(401, null).messageArguments)
        assertEquals(emptyMap<String, String>(), AdapterError.Http(404, null).messageArguments)
    }

    @Test
    fun `a server error body's sentence rides as the reason and argument`() {
        val sentence = "workspace is not a directory on this machine. Name an existing absolute path."
        val error = AdapterError.Http(400, """{"error":"$sentence"}""")
        assertEquals(ErrorReason.SERVER_SAID, error.reason)
        assertEquals(mapOf("said" to sentence), error.messageArguments)
    }

    @Test
    fun `a non-JSON error body falls back to the status`() {
        val error = AdapterError.Http(400, "<html>bad gateway</html>")
        assertEquals(ErrorReason.SERVER_ERROR_STATUS, error.reason)
        assertEquals(mapOf("status" to "400"), error.messageArguments)
    }

    @Test
    fun `a generic auth status keeps the rejected-key reason over a server body`() {
        val error = AdapterError.Http(403, """{"error":"unauthorized"}""")
        assertEquals(ErrorReason.API_KEY_REJECTED, error.reason)
    }

    @Test
    fun `a hub seat refusal persists the seat-required reason, not the server's english`() {
        val error = AdapterError.ServerRefused("reaching a session needs a team seat.")
        assertEquals(ErrorReason.SEAT_REQUIRED, error.reason)
        assertTrue(error.messageArguments.isEmpty())
    }

    @Test
    fun `a whitespace-only server sentence falls back to the status`() {
        val error = AdapterError.Http(400, """{"error":"   "}""")
        assertEquals(ErrorReason.SERVER_ERROR_STATUS, error.reason)
    }

    @Test
    fun `an overlong server sentence is bounded before it is persisted`() {
        val long = "x".repeat(500)
        val error = AdapterError.Http(400, """{"error":"$long"}""")
        val said = error.messageArguments["said"]
        assertEquals(ErrorReason.SERVER_SAID, error.reason)
        assertTrue("said was $said", said != null && said.length <= 201 && said.endsWith("…"))
    }

    @Test
    fun `a rate limit carries the reset as a number`() {
        assertEquals(
            mapOf("resets_at" to "1700000000"),
            AdapterError.RateLimited(1_700_000_000).messageArguments,
        )
    }
}
