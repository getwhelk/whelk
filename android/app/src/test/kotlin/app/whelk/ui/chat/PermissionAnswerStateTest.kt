package app.whelk.ui.chat

import app.whelk.core.event.PermissionOption
import app.whelk.core.event.PermissionOptionKind
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class PermissionAnswerStateTest {
    private val allow = PermissionOption(id = "allow", label = "Allow once", kind = PermissionOptionKind.ALLOW)
    private val deny = PermissionOption(id = "deny", label = "Refuse", kind = PermissionOptionKind.DENY)

    @Test
    fun aTapCommitsTheChosenOptionAtOnce() {
        val state = PermissionAnswerState()
        assertNull(state.committed.value)

        assertTrue(state.commit(allow))

        assertEquals(allow, state.committed.value)
    }

    @Test
    fun aSecondTapIsBlockedWhileTheAnswerIsInFlight() {
        val state = PermissionAnswerState()
        state.commit(allow)

        assertFalse(state.commit(deny))

        assertEquals(allow, state.committed.value)
    }

    @Test
    fun aFailedAnswerRestoresTheOptions() {
        val state = PermissionAnswerState()
        state.commit(allow)

        state.restore()

        assertNull(state.committed.value)
        assertTrue(state.commit(deny))
        assertEquals(deny, state.committed.value)
    }
}
