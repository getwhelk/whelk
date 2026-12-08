package app.whelk.ui.chat

import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import uniffi.whelk_core.draggedLink

class DragAndDropTest {
    @Test
    fun `a dropped file stays an attachment and a web link or text goes into the composer`() {
        val drops =
            sortDrops(
                listOf(
                    "content://media/external/images/1",
                    "file:///sdcard/notes.md",
                    "https://getwhelk.com/docs",
                    "Review WHK-1430",
                    "   ",
                ),
            )

        assertEquals(listOf("content://media/external/images/1", "file:///sdcard/notes.md"), drops.attachments)
        assertEquals(listOf("https://getwhelk.com/docs", "Review WHK-1430"), drops.text)
    }

    @Test
    fun `dropped text goes in at the caret and does not touch the rest of the draft`() {
        val field = TextFieldValue("read this", TextRange(4))

        val dropped = field.withDropped("https://a.b")

        assertEquals("read https://a.b this", dropped.text)
        assertEquals(TextRange(16), dropped.selection)
    }

    @Test
    fun `dropped text replaces the selection and counts the caret in characters`() {
        val field = TextFieldValue("café old", TextRange(5, 8))

        val dropped = field.withDropped("new")

        assertEquals("café new", dropped.text)
        assertEquals(TextRange(8), dropped.selection)
    }

    @Test
    fun `a lone web address drags as a link and prose drags as text only`() {
        assertEquals("https://getwhelk.com", draggedLink("https://getwhelk.com"))
        assertNull(draggedLink("see https://getwhelk.com"))
    }
}
