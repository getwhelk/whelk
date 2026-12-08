package app.whelk.core.event

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class ModelViewLinesTest {
    @Test
    fun an_absent_model_view_has_no_lines() {
        assertTrue(ModelView().modelViewLines().isEmpty())
    }

    @Test
    fun the_lines_show_each_section_that_is_present() {
        val lines =
            ModelView(
                fields = listOf("id", "title"),
                file = "/src/main.rs",
                redacted = listOf(Redacted("secret", 2), Redacted("token", 1)),
            ).modelViewLines()
        assertEquals(
            listOf(
                ModelViewLine.Fields("id, title"),
                ModelViewLine.File("/src/main.rs"),
                ModelViewLine.Redactions("secret: 2, token: 1"),
            ),
            lines,
        )
    }

    @Test
    fun only_the_present_sections_appear() {
        assertEquals(
            listOf(ModelViewLine.File("/a.txt")),
            ModelView(file = "/a.txt").modelViewLines(),
        )
    }
}
