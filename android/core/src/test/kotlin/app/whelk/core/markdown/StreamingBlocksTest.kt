package app.whelk.core.markdown

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.whelk_core.parseBlocks

class StreamingBlocksTest {
    private val answer =
        (
            "The record keeps every word, and **nothing** leaves it.\n" +
                "1. one\n\n2. two\n\n```kotlin\nfun main() {\n\nval total = 1\n}\n```\n\n> quoted\n\n"
        ).repeat(250)

    @Test
    fun aStreamedAnswerParsesEachClosedBlockOnce() {
        var parsed = 0
        var reparsed = 0
        val blocks =
            StreamingBlocks { text ->
                parsed += text.length
                parseBlocks(text)
            }
        for (flush in 1..200) {
            val end = answer.length * flush / 200
            reparsed += end
            assertEquals(parseBlocks(answer.substring(0, end)), blocks.blocks(answer.substring(0, end)))
        }
        assertTrue("parsed $parsed characters, a full re-parse is $reparsed", parsed * 20 < reparsed)
    }

    @Test
    fun textThatDoesNotExtendTheLastStartsAgain() {
        val blocks = StreamingBlocks()
        blocks.blocks("one\n\ntwo")
        assertEquals(parseBlocks("other\n\nthree"), blocks.blocks("other\n\nthree"))
    }
}
