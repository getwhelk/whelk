package app.whelk.ui

import app.whelk.core.adapter.AdapterError
import app.whelk.core.adapter.AdapterException
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class SyncFailureKindTest {
    @Test
    fun `a 401 is an auth failure`() {
        assertEquals(SyncFailure.Auth, syncFailureKind(AdapterError.Http(401)))
    }

    @Test
    fun `a 403 is an auth failure`() {
        assertEquals(SyncFailure.Auth, syncFailureKind(AdapterError.Http(403)))
    }

    @Test
    fun `an unexpected status carries the code`() {
        assertEquals(SyncFailure.Status(503), syncFailureKind(AdapterError.Http(503)))
    }

    @Test
    fun `a server that does not answer is unreachable`() {
        assertEquals(
            SyncFailure.Unreachable,
            syncFailureKind(
                AdapterError.AgentUnreachable("gpu-box:41235", 30, AdapterError.AgentUnreachable.Cause.REFUSED),
            ),
        )
        assertEquals(SyncFailure.Unreachable, syncFailureKind(AdapterError.ConnectivityTimeout(30)))
        assertEquals(SyncFailure.Unreachable, syncFailureKind(java.io.IOException("reset")))
    }

    @Test
    fun `an answer the app cannot read is not unreachable`() {
        assertEquals(SyncFailure.Unreadable, syncFailureKind(AdapterError.ServerAnswerUnreadable))
        assertEquals(
            SyncFailure.Unreadable,
            syncFailureKind(AdapterException(AdapterError.ServerAnswerUnreadable)),
        )
    }

    @Test
    fun `a failure in the app keeps its detail`() {
        val kind = syncFailureKind(IllegalStateException("record refused the remote rows"))
        assertTrue(kind is SyncFailure.OnDevice)
        assertTrue((kind as SyncFailure.OnDevice).detail.contains("record refused the remote rows"))
    }
}
