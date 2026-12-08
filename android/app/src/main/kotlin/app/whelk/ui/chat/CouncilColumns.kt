package app.whelk.ui.chat

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import app.whelk.R
import app.whelk.core.event.CouncilRanking
import app.whelk.core.event.CouncilView
import app.whelk.core.event.TranscriptMessage
import app.whelk.ui.theme.WhelkSpacing
import app.whelk.ui.theme.WhelkTheme

/**
 * The council render (WHK-608): the seats side by side, each opinion in its own
 * column with its exposure badge, then the anonymized peer rankings, then the
 * chairman synthesis. A failed seat shows its per-column error in place of an
 * answer.
 */
@Composable
fun CouncilColumns(
    council: CouncilView,
    messages: List<TranscriptMessage>,
) {
    fun message(id: String): TranscriptMessage? = messages.firstOrNull { it.id == id }

    fun seat(server: String) = council.seats.firstOrNull { it.server == server }

    Column(verticalArrangement = Arrangement.spacedBy(WhelkSpacing.medium)) {
        Text(
            stringResource(R.string.council_label),
            style = WhelkTheme.type.label(11),
            color = WhelkTheme.colors.secondary,
        )
        Row(
            modifier = Modifier.horizontalScroll(rememberScrollState()),
            horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.medium),
        ) {
            council.opinions.forEach { column ->
                val seat = seat(column.server)
                CouncilColumnCard(
                    server = column.server,
                    model = seat?.model,
                    exposure = seat?.exposure,
                    message = message(column.messageId),
                )
            }
        }
        if (council.rankings.isNotEmpty()) {
            CouncilRankings(council.rankings)
        }
        council.synthesis?.let { id ->
            message(id)?.let { synthesis ->
                CouncilSynthesis(council.chairman, synthesis)
            }
        }
    }
}

@Composable
private fun CouncilColumnCard(
    server: String,
    model: String?,
    exposure: String?,
    message: TranscriptMessage?,
) {
    val context = LocalContext.current
    val isCloud = exposure?.lowercase() == "cloud"
    Column(
        modifier =
            Modifier
                .width(260.dp)
                .background(WhelkTheme.colors.surface)
                .border(WhelkSpacing.hairline, WhelkTheme.colors.hairline)
                .padding(WhelkSpacing.medium),
        verticalArrangement = Arrangement.spacedBy(WhelkSpacing.small),
    ) {
        Row(horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.small)) {
            if (isCloud) {
                Box(
                    Modifier
                        .width(WhelkSpacing.accentRule)
                        .height(14.dp)
                        .background(WhelkTheme.colors.work),
                )
            }
            Text(server, style = WhelkTheme.type.data(13), color = WhelkTheme.colors.foreground)
            Spacer(Modifier.width(WhelkSpacing.small))
            Text(
                (exposure ?: "").uppercase(),
                style = WhelkTheme.type.label(10),
                color = if (isCloud) WhelkTheme.colors.work else WhelkTheme.colors.secondary,
            )
        }
        model?.let {
            Text(it, style = WhelkTheme.type.data(11), color = WhelkTheme.colors.secondary)
        }
        Box(Modifier.fillMaxWidth().height(WhelkSpacing.hairline).background(WhelkTheme.colors.hairline))
        val text = message?.text.orEmpty()
        when {
            text.isNotEmpty() ->
                Text(text, style = WhelkTheme.type.ui(16), color = WhelkTheme.colors.foreground)
            message?.error != null ->
                Text(
                    message.error!!.displayMessage(context.resources),
                    style = WhelkTheme.type.ui(14),
                    color = WhelkTheme.colors.foreground,
                )
            else ->
                Text(
                    stringResource(R.string.council_waiting),
                    style = WhelkTheme.type.ui(14),
                    color = WhelkTheme.colors.foreground,
                )
        }
    }
}

@Composable
private fun CouncilRankings(rankings: List<CouncilRanking>) {
    Column(
        modifier =
            Modifier
                .fillMaxWidth()
                .background(WhelkTheme.colors.surface)
                .border(WhelkSpacing.hairline, WhelkTheme.colors.hairline)
                .padding(WhelkSpacing.medium),
        verticalArrangement = Arrangement.spacedBy(WhelkSpacing.tight),
    ) {
        Text(
            stringResource(R.string.council_peer_review),
            style = WhelkTheme.type.label(11),
            color = WhelkTheme.colors.secondary,
        )
        rankings.forEach { ranking ->
            Row(horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.small)) {
                Text(ranking.ranker, style = WhelkTheme.type.data(12), color = WhelkTheme.colors.foreground)
                Text(
                    ranking.ranked.joinToString(" > "),
                    style = WhelkTheme.type.data(12),
                    color = WhelkTheme.colors.secondary,
                )
            }
        }
    }
}

@Composable
private fun CouncilSynthesis(
    server: String?,
    message: TranscriptMessage,
) {
    val context = LocalContext.current
    Row(
        modifier =
            Modifier
                .fillMaxWidth()
                .background(WhelkTheme.colors.surface)
                .border(WhelkSpacing.hairline, WhelkTheme.colors.hairline),
    ) {
        Box(
            Modifier
                .width(WhelkSpacing.accentRule)
                .height(60.dp)
                .background(WhelkTheme.colors.accent),
        )
        Column(
            modifier = Modifier.padding(WhelkSpacing.medium),
            verticalArrangement = Arrangement.spacedBy(WhelkSpacing.small),
        ) {
            Row(horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.small)) {
                Text(
                    stringResource(R.string.council_synthesis),
                    style = WhelkTheme.type.label(11),
                    color = WhelkTheme.colors.secondary,
                )
                server?.let {
                    Text(it, style = WhelkTheme.type.data(11), color = WhelkTheme.colors.secondary)
                }
            }
            val text = message.text
            if (text.isNotEmpty()) {
                Text(text, style = WhelkTheme.type.ui(16), color = WhelkTheme.colors.foreground)
            } else {
                message.error?.let {
                    Text(
                        it.displayMessage(context.resources),
                        style = WhelkTheme.type.ui(14),
                        color = WhelkTheme.colors.foreground,
                    )
                }
            }
        }
    }
}
