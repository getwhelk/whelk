package app.whelk.core.adapter

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class HubRetryTest {
    private fun run(
        token: String?,
        member: String?,
        statuses: List<Int>,
    ): List<String?> {
        val sent = mutableListOf<String?>()
        var index = 0
        WhelkHubAdapter.withCredentialRetry(
            token,
            member,
            { status: Int -> status == 401 || status == 403 },
        ) { bearer ->
            sent.add(bearer)
            statuses.getOrElse(index++) { 200 }
        }
        return sent
    }

    @Test
    fun `a stale lease falls back to the member token, in that order`() {
        assertEquals(listOf("lease", "member"), run("lease", "member", listOf(403, 200)))
    }

    @Test
    fun `a lease that is accepted never sends the member`() {
        assertEquals(listOf("lease"), run("lease", "member", listOf(200)))
    }

    @Test
    fun `without a second credential the member is not resent`() {
        assertEquals(listOf("member"), run("member", "member", listOf(403)))
    }

    @Test
    fun `a whitespace member is not a second credential`() {
        assertEquals(listOf("lease"), run("lease", "  ", listOf(403)))
    }

    @Test
    fun `the event stream reopens with the member on a refusal, and not otherwise`() {
        assertEquals("member", WhelkHubAdapter.retryBearer(403, "lease", "member"))
        assertEquals("member", WhelkHubAdapter.retryBearer(401, "lease", "member"))
        assertNull(WhelkHubAdapter.retryBearer(200, "lease", "member"))
        assertNull(WhelkHubAdapter.retryBearer(403, "member", "member"))
        assertNull(WhelkHubAdapter.retryBearer(403, "lease", "  "))
    }

    @Test
    fun `the mint pre-flight falls through only on a refusal`() {
        assertTrue(WhelkHubAdapter.mintFallsThrough(AdapterError.Http(403, null)))
        assertTrue(WhelkHubAdapter.mintFallsThrough(AdapterError.Http(401, null)))
        assertFalse(WhelkHubAdapter.mintFallsThrough(AdapterError.Http(500, null)))
        assertFalse(WhelkHubAdapter.mintFallsThrough(AdapterError.ProtocolMismatch("h", 2, 1)))
    }
}
