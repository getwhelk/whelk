package app.whelk.ui.components

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.selection.DisableSelection
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.RectangleShape
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.withStyle
import app.whelk.core.markdown.StreamingBlocks
import app.whelk.core.trace.SpeedTrace
import app.whelk.ui.chat.CLIP_LABEL
import app.whelk.ui.chat.dragTextOut
import app.whelk.ui.theme.WhelkColors
import app.whelk.ui.theme.WhelkSpacing
import app.whelk.ui.theme.WhelkTheme
import uniffi.whelk_core.MarkdownBlock
import uniffi.whelk_core.MarkdownSpan
import uniffi.whelk_core.TokenKind
import uniffi.whelk_core.bulletGlyph
import uniffi.whelk_core.highlight

@Composable
fun MarkdownText(
    markdown: String,
    modifier: Modifier = Modifier,
) {
    val stream = remember { StreamingBlocks() }
    val blocks = remember(markdown) { SpeedTrace.section(SpeedTrace.MARKDOWN_PARSE) { stream.blocks(markdown) } }
    val bullet = remember { bulletGlyph() }
    Column(modifier) {
        blocks.forEach { block ->
            when (block) {
                is MarkdownBlock.Code -> CodeBlock(block)
                is MarkdownBlock.Heading ->
                    Text(
                        text = inline(block.spans),
                        style =
                            WhelkTheme.type
                                .ui(headingSize(block.level))
                                .copy(fontWeight = FontWeight.SemiBold),
                        color = WhelkTheme.colors.foreground,
                        modifier =
                            Modifier.padding(
                                top = WhelkSpacing.medium,
                                bottom = WhelkSpacing.tight,
                            ),
                    )

                is MarkdownBlock.Bullet ->
                    Row(
                        Modifier.padding(bottom = WhelkSpacing.tight),
                    ) {
                        Text(
                            text = block.marker.ifEmpty { bullet },
                            style = WhelkTheme.type.ui(17),
                            color = WhelkTheme.colors.secondary,
                            modifier = Modifier.padding(end = WhelkSpacing.small),
                        )
                        Text(
                            text = inline(block.spans),
                            style = WhelkTheme.type.ui(17),
                            color = WhelkTheme.colors.foreground,
                        )
                    }

                is MarkdownBlock.Quote ->
                    Row(
                        Modifier
                            .padding(bottom = WhelkSpacing.small)
                            .height(IntrinsicSize.Min),
                    ) {
                        Box(
                            Modifier
                                .width(WhelkSpacing.accentRule)
                                .fillMaxHeight()
                                .background(WhelkTheme.colors.hairline),
                        )
                        Text(
                            text = inline(block.spans),
                            style = WhelkTheme.type.ui(17),
                            color = WhelkTheme.colors.secondary,
                            modifier = Modifier.padding(start = WhelkSpacing.medium),
                        )
                    }

                is MarkdownBlock.Paragraph ->
                    Text(
                        text = inline(block.spans),
                        style = WhelkTheme.type.ui(17),
                        color = WhelkTheme.colors.foreground,
                        modifier = Modifier.padding(bottom = WhelkSpacing.small),
                    )
            }
        }
    }
}

@Composable
private fun CodeBlock(block: MarkdownBlock.Code) {
    Column(
        Modifier
            .fillMaxWidth()
            .padding(vertical = WhelkSpacing.small)
            .dragTextOut(CLIP_LABEL, block.text)
            .background(WhelkTheme.colors.surface, RectangleShape)
            .border(WhelkSpacing.hairline, WhelkTheme.colors.hairlineEmphasis, RectangleShape),
    ) {
        if (block.language.isNotEmpty()) {
            DisableSelection {
                LedgerLabel(
                    block.language,
                    Modifier.padding(
                        start = WhelkSpacing.medium,
                        top = WhelkSpacing.small,
                    ),
                )
            }
        }
        val colors = WhelkTheme.colors
        val painted =
            remember(block.text, block.language, colors) {
                highlighted(block.text, block.language, colors)
            }
        Text(
            text = painted,
            style = WhelkTheme.type.data(13),
            color = WhelkTheme.colors.foreground,
            modifier =
                Modifier
                    .horizontalScroll(rememberScrollState())
                    .padding(WhelkSpacing.medium),
        )
    }
}

private fun highlighted(
    code: String,
    language: String,
    colors: WhelkColors,
): AnnotatedString =
    buildAnnotatedString {
        for (token in highlight(code, language.ifEmpty { null })) {
            val color =
                when (token.kind) {
                    TokenKind.COMMENT -> colors.secondary
                    TokenKind.STR -> colors.success
                    TokenKind.NUMBER -> colors.failure
                    TokenKind.KEYWORD -> colors.foreground.copy(alpha = 0.75f)
                    TokenKind.TYPE -> colors.secondary
                    TokenKind.PLAIN -> null
                }
            if (color == null) {
                append(token.text)
            } else {
                val italic = if (token.kind == TokenKind.COMMENT) FontStyle.Italic else null
                withStyle(SpanStyle(color = color, fontStyle = italic)) { append(token.text) }
            }
        }
    }

private fun headingSize(level: UByte): Int =
    when (level.toInt()) {
        1 -> 26
        2 -> 22
        else -> 19
    }

@Composable
private fun inline(spans: List<MarkdownSpan>): AnnotatedString {
    val colors = WhelkTheme.colors
    return remember(spans, colors) {
        buildAnnotatedString {
            spans.forEach { span ->
                when (span) {
                    is MarkdownSpan.Text -> append(span.text)
                    is MarkdownSpan.Code ->
                        withSpan(SpanStyle(fontFamily = FontFamily.Monospace)) {
                            append(span.text)
                        }
                    is MarkdownSpan.Bold ->
                        withSpan(SpanStyle(fontWeight = FontWeight.Bold)) { append(span.text) }
                    is MarkdownSpan.Italic ->
                        withSpan(SpanStyle(fontStyle = FontStyle.Italic)) { append(span.text) }
                    is MarkdownSpan.Link ->
                        withSpan(
                            SpanStyle(
                                color = colors.accent,
                                textDecoration = TextDecoration.Underline,
                            ),
                        ) {
                            append(span.text)
                        }
                }
            }
        }
    }
}

private inline fun AnnotatedString.Builder.withSpan(
    style: SpanStyle,
    block: AnnotatedString.Builder.() -> Unit,
) {
    val start = length
    block()
    addStyle(style, start, length)
}
