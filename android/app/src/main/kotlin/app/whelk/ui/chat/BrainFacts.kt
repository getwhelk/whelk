package app.whelk.ui.chat

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.RectangleShape
import androidx.compose.ui.res.stringResource
import app.whelk.R
import app.whelk.core.event.Segment
import app.whelk.core.event.TranscriptMessage
import app.whelk.ui.theme.WhelkSpacing
import app.whelk.ui.theme.WhelkTheme
import uniffi.whelk_core.BrainCall
import uniffi.whelk_core.BrainEntity
import uniffi.whelk_core.BrainFact
import uniffi.whelk_core.brainAbstainLine
import uniffi.whelk_core.brainAnswer
import uniffi.whelk_core.brainCitations
import uniffi.whelk_core.brainSourceLine
import uniffi.whelk_core.factValidity

fun List<TranscriptMessage>.brainCalls(): List<BrainCall> =
    flatMap { it.segments }.mapNotNull { segment ->
        val view = (segment as? Segment.Tool)?.view
        val result = view?.result
        if (view == null || result == null || brainAnswer(view.name, result) == null) {
            null
        } else {
            BrainCall(view.name, result)
        }
    }

fun TranscriptMessage.citedBrainFacts(calls: List<BrainCall>): List<BrainFact> {
    if (calls.isEmpty()) return emptyList()
    val text = segments.filterIsInstance<Segment.Text>().joinToString("\n") { it.text }
    return brainCitations(text, calls)
}

@Composable
fun BrainFacts(
    facts: List<BrainFact>,
    modifier: Modifier = Modifier,
    entities: List<BrainEntity> = emptyList(),
    cited: Boolean = false,
    abstained: Boolean = false,
    reason: String? = null,
) {
    Column(
        modifier
            .fillMaxWidth()
            .padding(vertical = WhelkSpacing.tight)
            .background(WhelkTheme.colors.surface, RectangleShape)
            .border(WhelkSpacing.hairline, WhelkTheme.colors.hairline, RectangleShape)
            .padding(WhelkSpacing.medium),
        verticalArrangement = Arrangement.spacedBy(WhelkSpacing.small),
    ) {
        Text(
            text = stringResource(if (cited) R.string.brain_cited else R.string.brain_badge),
            style = WhelkTheme.type.ui(12),
            color = WhelkTheme.colors.secondary,
        )
        if (abstained) {
            Text(
                text = brainAbstainLine(reason),
                style = WhelkTheme.type.ui(14),
                color = WhelkTheme.colors.foreground,
            )
            return@Column
        }
        entities.forEach { entity ->
            Text(
                text = entity.summary?.let { "${entity.name}: $it" } ?: entity.name,
                style = WhelkTheme.type.ui(14),
                color = WhelkTheme.colors.foreground,
            )
        }
        facts.forEach { fact ->
            Column {
                Text(
                    text = fact.text,
                    style = WhelkTheme.type.ui(14),
                    color = WhelkTheme.colors.foreground,
                )
                Text(
                    text = factValidity(fact.validAt, fact.invalidAt).label,
                    style = WhelkTheme.type.ui(12),
                    color = WhelkTheme.colors.secondary,
                )
                fact.sources.forEach { source ->
                    Text(
                        text = brainSourceLine(source),
                        style = WhelkTheme.type.data(11),
                        color = WhelkTheme.colors.secondary,
                    )
                }
            }
        }
    }
}
