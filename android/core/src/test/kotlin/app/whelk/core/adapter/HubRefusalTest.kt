package app.whelk.core.adapter

import app.whelk.core.event.ErrorReason
import org.junit.Assert.assertEquals
import org.junit.Test

class HubRefusalTest {
    @Test
    fun `a 403 with a sentence is a seat refusal and a 401 keeps the server sentence`() {
        val seat = WhelkHubAdapter.classifyRefusal(403, """{"error":"This conversation needs a seat."}""")
        assertEquals(ErrorReason.SEAT_REQUIRED, seat.reason)

        val said = WhelkHubAdapter.classifyRefusal(401, """{"error":"This conversation needs a seat."}""")
        assertEquals(ErrorReason.SERVER_SAID, said.reason)

        val badToken = WhelkHubAdapter.classifyRefusal(401, """{"error":"unauthorized"}""")
        assertEquals(ErrorReason.API_KEY_REJECTED, badToken.reason)
    }

    @Test
    fun `a 403 with no readable sentence stays a bad token`() {
        val bare = WhelkHubAdapter.classifyRefusal(403, "")
        assertEquals(ErrorReason.API_KEY_REJECTED, bare.reason)
    }
}
