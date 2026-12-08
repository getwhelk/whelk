package app.whelk.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import app.whelk.R
import app.whelk.ui.components.HairlineDivider
import app.whelk.ui.components.LedgerLabel
import app.whelk.ui.components.LedgerRow
import app.whelk.ui.components.OutlineButton
import app.whelk.ui.components.SealPill
import app.whelk.ui.components.TextLink
import app.whelk.ui.theme.WhelkSpacing
import app.whelk.ui.theme.WhelkTheme
import uniffi.whelk_core.PairingProblem

@Composable
fun ShareServersScreen(
    onShare: () -> Unit,
    withheldFromCode: List<String>,
    onBack: () -> Unit,
    modifier: Modifier = Modifier,
    includePresets: Boolean = false,
    onIncludePresetsChange: (Boolean) -> Unit = {},
    shareProblem: PairingProblem? = null,
) {
    Column(
        modifier
            .fillMaxSize()
            .background(WhelkTheme.colors.background)
            .windowInsetsPadding(WindowInsets.safeDrawing)
            .verticalScroll(rememberScrollState()),
    ) {
        TextLink(
            text = stringResource(R.string.back),
            onClick = onBack,
            modifier = Modifier.padding(WhelkSpacing.large),
        )
        HairlineDivider()

        Column(
            Modifier.padding(WhelkSpacing.large),
            verticalArrangement = Arrangement.spacedBy(WhelkSpacing.medium),
        ) {
            LedgerLabel(stringResource(R.string.pair_share_label))
            Text(
                text = stringResource(R.string.pair_share_intro),
                style = WhelkTheme.type.ui(15),
                color = WhelkTheme.colors.foreground,
            )
            if (withheldFromCode.isNotEmpty()) {
                Text(
                    text = stringResource(R.string.pair_share_withheld, withheldFromCode.joinToString(", ")),
                    style = WhelkTheme.type.ui(13),
                    color = WhelkTheme.colors.foreground,
                )
            }
            LedgerRow(
                selected = false,
                onClick = { onIncludePresetsChange(!includePresets) },
                role = Role.Switch,
                checked = includePresets,
            ) {
                Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                    Text(
                        text = stringResource(R.string.pair_share_presets),
                        style = WhelkTheme.type.ui(15),
                        color = WhelkTheme.colors.foreground,
                        modifier = Modifier.weight(1f),
                    )
                    if (includePresets) SealPill(stringResource(R.string.pair_share_presets_on))
                }
            }
            shareProblem?.let {
                Text(
                    text = shareSentence(it),
                    style = WhelkTheme.type.ui(15),
                    color = WhelkTheme.colors.foreground,
                )
            }
            OutlineButton(
                label = stringResource(R.string.pair_share),
                onClick = onShare,
                enabled = shareProblem == null,
            )
        }
    }
}

@Composable
private fun shareSentence(problem: PairingProblem): String =
    when (problem) {
        is PairingProblem.TooManyEntries -> stringResource(R.string.pair_share_too_large)
        else -> stringResource(R.string.pair_share_refused)
    }
