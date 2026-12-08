package app.whelk.push

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class WakeNotificationTest {
    @Test
    fun `each conversation has its own stable notification id, apart from the plain wake`() {
        val a = WakeNotification.parkedId("conv-a")
        assertEquals("the id is a function of the conversation", a, WakeNotification.parkedId("conv-a"))
        assertNotEquals(a, WakeNotification.parkedId("conv-b"))
        assertTrue("never the plain wake's id", a != WakeNotification.PLAIN_ID)
        assertTrue("positive, as Android wants", a > 0)
    }

    @Test
    fun `at most three options become buttons, in the server's order`() {
        val labels = listOf("Allow once", "Allow always", "Deny", "Ask me later")
        assertEquals(labels.take(3), WakeNotification.actionsShown(labels))
        assertEquals(listOf("Deny"), WakeNotification.actionsShown(listOf("Deny")))
    }
}
