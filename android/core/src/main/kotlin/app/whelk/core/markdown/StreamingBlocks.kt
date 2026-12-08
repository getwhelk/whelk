package app.whelk.core.markdown

import uniffi.whelk_core.MarkdownBlock
import uniffi.whelk_core.MarkdownStream
import uniffi.whelk_core.parseBlocks

class StreamingBlocks(
    private val parse: (String) -> List<MarkdownBlock> = ::parseBlocks,
) {
    private val stream = MarkdownStream()
    private val closed = mutableListOf<MarkdownBlock>()

    fun blocks(markdown: String): List<MarkdownBlock> {
        val chunks = stream.advance(markdown)
        if (chunks.reset) closed.clear()
        if (chunks.closed.isNotEmpty()) closed += parse(chunks.closed)
        return closed + parse(chunks.open)
    }
}
