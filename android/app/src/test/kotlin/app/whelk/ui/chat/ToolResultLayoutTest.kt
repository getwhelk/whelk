package app.whelk.ui.chat

import app.whelk.core.event.ToolResultPart
import org.junit.Assert.assertEquals
import org.junit.Test

class ToolResultLayoutTest {
    @Test
    fun `an edit's diff shows open and other parts fold`() {
        val diff = ToolResultPart.Diff(path = "f.txt", diff = "@@ -1 +1 @@\n-a\n+b")
        val text = ToolResultPart.Text(text = "Edited f.txt.")
        val (open, folded) = splitToolParts(listOf(text, diff))
        assertEquals(listOf(diff), open)
        assertEquals(listOf(text), folded)
    }

    @Test
    fun `an image part folds under output and a diff stays open`() {
        val image = ToolResultPart.Image(mediaType = "image/png", data = "aGVsbG8=")
        val diff = ToolResultPart.Diff(path = "f.txt", diff = "@@ -1 +1 @@\n-a\n+b")
        val (open, folded) = splitToolParts(listOf(image, diff))
        assertEquals(listOf(diff), open)
        assertEquals(listOf(image), folded)
    }

    @Test
    fun `an image part carries its media type and base64 data`() {
        val image = ToolResultPart.Image(mediaType = "image/png", data = "aGVsbG8=")
        assertEquals("image/png", image.mediaType)
        assertEquals("aGVsbG8=", image.data)
    }
}
