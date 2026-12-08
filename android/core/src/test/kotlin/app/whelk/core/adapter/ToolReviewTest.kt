package app.whelk.core.adapter

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File

class ToolReviewTest {
    private val fixture =
        File("../../WhelkKit/Tests/WhelkKitTests/Fixtures/wire/tools.json").let { file ->
            assertTrue("shared tools fixture not found at ${file.absolutePath}", file.exists())
            file.readText()
        }

    @Test
    fun `the listing decodes from the shared fixture`() {
        val review = ToolReview.parse(fixture)
        assertEquals(listOf("home.get_states", "scr.read"), review.tools.map { it.name })
        val api = review.tools[0]
        assertEquals(ReviewedTool.OPENAPI_KIND, api.kind)
        assertFalse(api.enabled)
        assertEquals(true, api.reads)
        val brought = review.tools[1]
        assertEquals(ReviewedTool.MCP_KIND, brought.kind)
        assertTrue(brought.enabled)
        assertNull(brought.reads)
        assertEquals(2, brought.version)
        assertEquals("Read one task.", brought.description)
        assertEquals(1_760_000_000L, brought.versions[1].at)
        assertEquals(listOf(ToolDiffLine.REMOVED, ToolDiffLine.ADDED), brought.versions[1].diff.map { it.op })
        val source = review.sources.single()
        assertEquals("http://10.0.0.2", source.baseUrl)
        assertTrue(source.credential)
        assertEquals(1, source.skipped.size)
        assertFalse(source.drafting)
    }

    @Test
    fun `a changed row replaces only its own tool`() {
        val review = ToolReview.parse(fixture)
        val changed = review.tools[1].copy(enabled = false)
        val next = review.replacing(changed)
        assertEquals(review.tools[0], next.tools[0])
        assertFalse(next.tools[1].enabled)
    }
}
