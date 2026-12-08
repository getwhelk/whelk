package app.whelk.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextAlign
import app.whelk.R
import app.whelk.core.usage.Usage
import app.whelk.ui.components.HairlineDivider
import app.whelk.ui.components.LedgerLabel
import app.whelk.ui.components.TextLink
import app.whelk.ui.theme.WhelkSpacing
import app.whelk.ui.theme.WhelkTheme
import uniffi.whelk_core.ModelMetrics
import java.time.Month
import java.time.format.TextStyle
import java.util.Locale

@Composable
fun UsageScreen(
    metrics: List<ModelMetrics>?,
    onBack: () -> Unit,
    hubSpend: List<HubSpend> = emptyList(),
) {
    Column(
        Modifier
            .fillMaxSize()
            .background(WhelkTheme.colors.background)
            .windowInsetsPadding(WindowInsets.safeDrawing)
            .verticalScroll(rememberScrollState()),
    ) {
        Row(
            Modifier.padding(WhelkSpacing.large),
            horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.medium),
        ) {
            TextLink(text = stringResource(R.string.back), onClick = onBack)
            Text(
                text = stringResource(R.string.usage_title),
                style = WhelkTheme.type.ui(20),
                color = WhelkTheme.colors.foreground,
            )
        }
        HairlineDivider()

        if (metrics == null) {
            Text(
                text =
                    "The record could not be read, so the token figures are missing. " +
                        "Your conversations are unchanged.",
                style = WhelkTheme.type.ui(15),
                color = WhelkTheme.colors.foreground,
                modifier =
                    Modifier
                        .padding(WhelkSpacing.large)
                        .fillMaxWidth()
                        .testTag("usage-unreadable"),
            )
            ConnectorSpend(hubSpend)
            return@Column
        }

        if (metrics.isEmpty()) {
            Text(
                text =
                    "No model turns yet. Send a few messages and your per-model " +
                        "tokens, latency, " +
                        "and cost estimates show up here.",
                style = WhelkTheme.type.ui(15),
                color = WhelkTheme.colors.secondary,
                textAlign = TextAlign.Start,
                modifier =
                    Modifier
                        .padding(WhelkSpacing.large)
                        .fillMaxWidth()
                        .testTag("usage-empty"),
            )
            ConnectorSpend(hubSpend)
            return@Column
        }

        val total = Usage.totalSpend(metrics)
        if (total != null) {
            LedgerLabel(stringResource(R.string.usage_cloud_spend), Modifier.padding(WhelkSpacing.large))
            HairlineDivider()
            Column(
                Modifier.padding(WhelkSpacing.large),
                verticalArrangement = Arrangement.spacedBy(WhelkSpacing.small),
            ) {
                Text(
                    text = Usage.currency(total),
                    style = WhelkTheme.type.data(20),
                    color = WhelkTheme.colors.foreground,
                    modifier = Modifier.testTag("usage-total-spend"),
                )
                Text(
                    text =
                        "Estimated from published prices for cloud models, last checked " +
                            "${lastCheckedLabel()}. Not a bill. Local models are free.",
                    style = WhelkTheme.type.ui(13),
                    color = WhelkTheme.colors.secondary,
                )
            }
        }

        metrics.forEach { model ->
            LedgerLabel(model.model ?: "Unknown model", Modifier.padding(WhelkSpacing.large))
            HairlineDivider()
            Column(
                Modifier.padding(WhelkSpacing.large),
                verticalArrangement = Arrangement.spacedBy(WhelkSpacing.small),
            ) {
                row("Turns", model.turns.toString())
                row(
                    "Tokens (in / out)",
                    "${model.promptTokens} / ${model.completionTokens}",
                )
                Usage.averageMillis(model.totalTtftMs, model.ttftSampleCount)?.let {
                    row("Avg. time to first token", "$it ms")
                }
                Usage.averageMillis(model.totalLatencyMs, model.latencySampleCount)?.let {
                    row("Avg. response time", String.format(Locale.US, "%.2f s", it / 1000.0))
                }
                row("Error rate", Usage.percentLabel(model))
                Usage.spend(model)?.let { row("Est. spend", Usage.currency(it)) }
            }
        }
        ConnectorSpend(hubSpend)
        Spacer(Modifier.height(WhelkSpacing.large))
    }
}

@Composable
private fun ConnectorSpend(rows: List<HubSpend>) {
    if (rows.isEmpty()) return
    LedgerLabel(stringResource(R.string.usage_connector_spend), Modifier.padding(WhelkSpacing.large))
    HairlineDivider()
    Column(
        Modifier.padding(WhelkSpacing.large),
        verticalArrangement = Arrangement.spacedBy(WhelkSpacing.small),
    ) {
        rows.forEach { entry ->
            row(entry.title, entry.spent)
            entry.loop?.let { loop ->
                row("Loop cap", loop.cap)
                row("Used by the loop", loop.used)
            }
        }
        Text(
            text =
                "Reported by each Whelk Server for a session it still holds. It is in the " +
                    "connector's own unit of account, so it is never combined with the " +
                    "cloud estimate, and a session the server has ended reports nothing.",
            style = WhelkTheme.type.ui(13),
            color = WhelkTheme.colors.secondary,
            modifier = Modifier.testTag("usage-connector-spend"),
        )
    }
}

@Composable
private fun row(
    label: String,
    value: String,
) {
    Row(
        Modifier.fillMaxWidth(),
        horizontalArrangement = Arrangement.SpaceBetween,
    ) {
        Text(label, style = WhelkTheme.type.ui(15), color = WhelkTheme.colors.foreground)
        Text(value, style = WhelkTheme.type.data(15), color = WhelkTheme.colors.secondary)
    }
}

internal fun lastCheckedLabel(): String {
    val month =
        Month
            .of(Usage.pricesCheckedMonth())
            .getDisplayName(TextStyle.FULL, Locale.getDefault())
    return "$month ${Usage.pricesCheckedYear()}"
}
