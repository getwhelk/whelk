package app.whelk.seat

import app.whelk.core.adapter.AdapterError
import app.whelk.core.adapter.AdapterException
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class SeatEnrollmentTest {
    @Test
    fun `a refused invite is told apart from a server that could not be reached`() {
        assertTrue(refusedByServer(AdapterException(AdapterError.Http(400, "that invite is not open on this server."))))
        assertFalse(refusedByServer(AdapterException(AdapterError.Http(502, null))))
        assertFalse(refusedByServer(IllegalStateException("offline")))
    }
}
