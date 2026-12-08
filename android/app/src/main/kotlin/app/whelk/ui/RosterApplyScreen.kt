package app.whelk.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import app.whelk.R
import app.whelk.ui.components.AccentButton
import app.whelk.ui.components.HairlineDivider
import app.whelk.ui.components.LedgerLabel
import app.whelk.ui.components.ServerExposureNotice
import app.whelk.ui.components.TextLink
import app.whelk.ui.theme.WhelkSpacing
import app.whelk.ui.theme.WhelkTheme
import kotlinx.coroutines.launch
import uniffi.whelk_core.PairingCode
import uniffi.whelk_core.PairingProblem
import uniffi.whelk_core.decodePairingCode

@Composable
fun RosterApplyScreen(
    rawCode: String,
    onApply: suspend (PairingCode) -> List<String>,
    onDone: () -> Unit,
    onBack: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val scope = rememberCoroutineScope()
    var code by remember { mutableStateOf<PairingCode?>(null) }
    var problem by remember { mutableStateOf<PairingProblem?>(null) }
    var busy by remember { mutableStateOf(false) }
    var outcome by remember { mutableStateOf<List<String>?>(null) }

    LaunchedEffect(rawCode) {
        val decoded = decodePairingCode(rawCode)
        code = decoded.code
        problem = decoded.problem
    }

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
            val lines = outcome
            when {
                lines != null -> {
                    LedgerLabel(stringResource(R.string.pair_outcome_title))
                    lines.forEach { line ->
                        Text(
                            text = line,
                            style = WhelkTheme.type.ui(15),
                            color = WhelkTheme.colors.foreground,
                        )
                    }
                    AccentButton(label = stringResource(R.string.pair_outcome_dismiss), onClick = onDone)
                }

                problem != null ->
                    Text(
                        text = sentence(problem!!),
                        style = WhelkTheme.type.ui(15),
                        color = WhelkTheme.colors.foreground,
                        modifier = Modifier.testTag("pairing-error"),
                    )

                code != null -> {
                    val decoded = code!!
                    LedgerLabel(stringResource(R.string.pair_carries))
                    for (server in decoded.servers) {
                        Text(
                            // lint-copy: not-user-facing a server name and its addresses
                            text = "${server.name ?: server.kind ?: ""} ${server.urls.joinToString(", ")}".trim(),
                            style = WhelkTheme.type.data(12),
                            color = WhelkTheme.colors.secondary,
                        )
                        server.urls.forEach { ServerExposureNotice(it) }
                    }
                    AccentButton(
                        label =
                            pluralStringResource(
                                R.plurals.pair_add,
                                decoded.servers.size,
                                decoded.servers.size,
                            ),
                        enabled = !busy,
                        onClick = {
                            busy = true
                            scope.launch {
                                outcome = onApply(decoded)
                                busy = false
                            }
                        },
                    )
                }

                else ->
                    Text(
                        text = stringResource(R.string.add_server_checking),
                        style = WhelkTheme.type.ui(15),
                        color = WhelkTheme.colors.secondary,
                    )
            }
        }
    }
}

@Composable
private fun sentence(problem: PairingProblem): String =
    when (problem) {
        is PairingProblem.UnsupportedVersion -> stringResource(R.string.pair_unsupported_version)
        is PairingProblem.NoUsableUrl -> stringResource(R.string.pair_no_usable_url)
        is PairingProblem.UnsupportedKind -> stringResource(R.string.pair_unsupported_kind, problem.kind)
        is PairingProblem.CloudKeyInCode -> stringResource(R.string.pair_cloud_key)
        is PairingProblem.TooManyEntries -> stringResource(R.string.pair_too_many)
        is PairingProblem.Malformed -> stringResource(R.string.pair_malformed)
    }
