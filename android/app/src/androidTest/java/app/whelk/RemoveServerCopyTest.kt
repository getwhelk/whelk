package app.whelk

import androidx.test.platform.app.InstrumentationRegistry
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class RemoveServerCopyTest {
    private val resources = InstrumentationRegistry.getInstrumentation().targetContext.resources

    @Test
    fun oneConversationReadsAsOne() {
        val text = resources.getQuantityString(R.plurals.server_remove_used, 1, 1)
        assertFalse("singular must not say \"1 conversations\"", text.contains("1 conversations"))
        assertTrue("singular should name one conversation", text.contains("One conversation"))
        assertTrue("and keep the consequence", text.contains("cannot send"))
    }

    @Test
    fun severalConversationsKeepTheNumber() {
        val text = resources.getQuantityString(R.plurals.server_remove_used, 4, 4)
        assertTrue("the real count is the trust signal", text.contains("4"))
        assertTrue(text.contains("conversations"))
    }

    @Test
    fun oneArmedConversationReadsAsOne() {
        val note = resources.getQuantityString(R.plurals.server_remove_armed_note, 1, 1)
        assertFalse("singular must not say \"1 of them are\"", note.contains("1 of them are"))
        assertTrue(note.contains("One of them uses"))
        assertTrue("and say what is lost", note.contains("host"))
    }

    @Test
    fun theMixedCaseStatesBothConsequences() {
        val head = resources.getQuantityString(R.plurals.server_remove_used, 4, 4)
        val note = resources.getQuantityString(R.plurals.server_remove_armed_note, 1, 1)
        assertTrue("the send-blocked consequence covers every conversation", head.contains("cannot send"))
        assertTrue("and the transcripts are kept", head.contains("transcripts"))
        assertTrue("the backed subset loses its host as well", note.contains("also loses"))
        assertTrue(note.contains("Add a workspace"))
    }

    @Test
    fun severalArmedConversationsKeepTheNumber() {
        val note = resources.getQuantityString(R.plurals.server_remove_armed_note, 3, 3)
        assertTrue(note.contains("3"))
        assertTrue(note.contains("use it"))
    }

    @Test
    fun noUsageIsItsOwnSentence() {
        val text = resources.getString(R.string.server_remove_unused)
        assertFalse(text.contains("0"))
        assertTrue(text.contains("No conversation uses this server"))
    }
}
