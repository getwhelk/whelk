package app.whelk.core.markdown

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.whelk_core.MarkdownBlock
import uniffi.whelk_core.MarkdownSpan
import uniffi.whelk_core.parseBlocks

class MarkdownTest {
    private fun MarkdownBlock.Paragraph.plain() = spans.plain()

    private fun MarkdownBlock.Bullet.plain() = spans.plain()

    private fun MarkdownBlock.Quote.plain() = spans.plain()

    private fun MarkdownBlock.Heading.plain() = spans.plain()

    private fun List<MarkdownSpan>.plain() =
        joinToString("") { span ->
            when (span) {
                is MarkdownSpan.Text -> span.text
                is MarkdownSpan.Bold -> span.text
                is MarkdownSpan.Italic -> span.text
                is MarkdownSpan.Code -> span.text
                is MarkdownSpan.Link -> span.text
            }
        }

    @Test
    fun `a numbered list becomes separate items, not one paragraph`() {
        val blocks =
            parseBlocks(
                """
                Key points:
                1. No rent.
                2. Every release is a free upgrade.
                3. Interfaces outlive models.
                """.trimIndent(),
            )
        val bullets = blocks.filterIsInstance<MarkdownBlock.Bullet>()
        assertEquals(3, bullets.size)
        assertEquals("1.", bullets[0].marker)
        assertEquals("No rent.", bullets[0].plain())
        assertEquals("3.", bullets[2].marker)
    }

    @Test
    fun `close-paren ordinals are lists too`() {
        val bullets =
            parseBlocks("1) first\n2) second")
                .filterIsInstance<MarkdownBlock.Bullet>()
        assertEquals(2, bullets.size)
    }

    @Test
    fun `dash and star bullets carry no marker of their own`() {
        val bullets = parseBlocks("- one\n* two").filterIsInstance<MarkdownBlock.Bullet>()
        assertEquals(2, bullets.size)
        assertTrue(bullets.all { it.marker.isEmpty() })
    }

    @Test
    fun `a decimal number is not an ordered list`() {
        val blocks = parseBlocks("1.5 seconds elapsed")
        assertTrue(blocks.single() is MarkdownBlock.Paragraph)
    }

    @Test
    fun `fenced code is taken verbatim and never re-parsed as markdown`() {
        val blocks =
            parseBlocks(
                """
                Here:
                ```bash
                echo *not italics*
                - not a bullet
                ```
                After.
                """.trimIndent(),
            )
        val code = blocks.filterIsInstance<MarkdownBlock.Code>().single()
        assertEquals("bash", code.language)
        assertEquals("echo *not italics*\n- not a bullet", code.text)
        assertTrue(
            blocks.filterIsInstance<MarkdownBlock.Paragraph>().any { it.plain() == "After." },
        )
    }

    @Test
    fun `an unterminated fence still yields a code block rather than losing the text`() {
        val code = parseBlocks("```\nunclosed").filterIsInstance<MarkdownBlock.Code>().single()
        assertEquals("unclosed", code.text)
    }

    @Test
    fun `a quoted line becomes a quote block, not a literal angle bracket`() {
        val quote =
            parseBlocks("> The harness is the durable asset.")
                .filterIsInstance<MarkdownBlock.Quote>()
                .single()
        assertEquals("The harness is the durable asset.", quote.plain())
    }

    @Test
    fun `a greater-than inside prose is not a quote`() {
        val blocks = parseBlocks("if a > b then swap")
        assertTrue(blocks.single() is MarkdownBlock.Paragraph)
    }

    @Test
    fun `headings carry their level`() {
        val headings =
            parseBlocks("# One\n## Two\n### Three")
                .filterIsInstance<MarkdownBlock.Heading>()
        assertEquals(listOf(1, 2, 3), headings.map { it.level.toInt() })
        assertEquals("One", headings[0].plain())
    }

    @Test
    fun `consecutive prose lines join into one paragraph`() {
        val blocks = parseBlocks("first line\nsecond line\n\nnew paragraph")
        val paragraphs = blocks.filterIsInstance<MarkdownBlock.Paragraph>()
        assertEquals(2, paragraphs.size)
        assertEquals("first line second line", paragraphs[0].plain())
    }
}
