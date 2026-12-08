package app.whelk.core.adapter

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class UpstreamAnswerTest {
    @Test
    fun `a cloud turn names the upstream that took it`() {
        assertEquals(
            UpstreamAnswer(upstream = "anthropic", cloud = true),
            UpstreamAnswer.from(exposure = "cloud", upstream = "anthropic"),
        )
    }

    @Test
    fun `a local turn is an answer too, so an earlier badge comes down`() {
        assertEquals(
            UpstreamAnswer(upstream = null, cloud = false),
            UpstreamAnswer.from(exposure = "local", upstream = " "),
        )
    }

    @Test
    fun `a bare model server sends no exposure, and the roster's word stands`() {
        assertNull(UpstreamAnswer.from(exposure = null, upstream = "box"))
        assertNull(UpstreamAnswer.from(exposure = "  ", upstream = null))
    }
}
