package app.whelk.ui.sync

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
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewmodel.compose.viewModel
import app.whelk.R
import app.whelk.ui.PartnerQr
import app.whelk.ui.components.AccentButton
import app.whelk.ui.components.HairlineDivider
import app.whelk.ui.components.LedgerLabel
import app.whelk.ui.components.LedgerTextField
import app.whelk.ui.components.OutlineButton
import app.whelk.ui.components.TextLink
import app.whelk.ui.theme.WhelkSpacing
import app.whelk.ui.theme.WhelkTheme

@Composable
fun SyncLinkScreen(
    onDone: () -> Unit,
    onBack: () -> Unit,
    modifier: Modifier = Modifier,
    viewModel: SyncLinkViewModel = viewModel(),
) {
    val phase by viewModel.phase.collectAsStateWithLifecycle()

    Column(
        modifier
            .fillMaxSize()
            .background(WhelkTheme.colors.background)
            .windowInsetsPadding(WindowInsets.safeDrawing)
            .verticalScroll(rememberScrollState()),
    ) {
        TextLink(
            text = stringResource(R.string.back),
            onClick = {
                viewModel.reset()
                onBack()
            },
            modifier = Modifier.padding(WhelkSpacing.large),
        )
        HairlineDivider()

        Column(
            Modifier.padding(WhelkSpacing.large),
            verticalArrangement = Arrangement.spacedBy(WhelkSpacing.medium),
        ) {
            Text(
                text = stringResource(R.string.sync_link_title),
                style = WhelkTheme.type.title(19),
                color = WhelkTheme.colors.foreground,
            )
            when (val current = phase) {
                is SyncLinkPhase.Choose -> ChoosePhase(viewModel)
                is SyncLinkPhase.Working ->
                    Body(stringResource(R.string.sync_link_working))
                is SyncLinkPhase.ShowId -> ShowIdPhase(current.id)
                is SyncLinkPhase.HolderConfirm ->
                    ConfirmPhase(current.code, viewModel::confirmHolder)
                is SyncLinkPhase.EnterId -> EnterIdPhase(viewModel)
                is SyncLinkPhase.JoinerConfirm ->
                    ConfirmPhase(current.code, viewModel::confirmJoiner)
                is SyncLinkPhase.Done -> DonePhase(onDone)
                is SyncLinkPhase.Failed -> FailedPhase(current.reason, viewModel::reset)
            }
        }
    }
}

@Composable
private fun ChoosePhase(viewModel: SyncLinkViewModel) {
    Body(stringResource(R.string.sync_link_intro))
    AccentButton(label = stringResource(R.string.sync_link_show), onClick = viewModel::startShow)
    OutlineButton(label = stringResource(R.string.sync_link_enter), onClick = viewModel::chooseEnter)
}

@Composable
private fun ShowIdPhase(id: String) {
    Body(stringResource(R.string.sync_link_show_intro))
    PartnerQr(id)
    LedgerLabel(stringResource(R.string.sync_link_id_label))
    Text(text = id, style = WhelkTheme.type.data(12), color = WhelkTheme.colors.foreground)
    Body(stringResource(R.string.sync_link_show_waiting))
}

@Composable
private fun EnterIdPhase(viewModel: SyncLinkViewModel) {
    var entry by remember { mutableStateOf("") }
    Body(stringResource(R.string.sync_link_enter_intro))
    QrScanSection(onScan = viewModel::beginJoin)
    LedgerTextField(
        value = entry,
        onValueChange = { entry = it },
        placeholder = stringResource(R.string.sync_link_id_hint),
        label = stringResource(R.string.sync_link_id_label),
        mono = true,
    )
    AccentButton(
        label = stringResource(R.string.sync_link_connect),
        enabled = entry.isNotBlank(),
        onClick = { viewModel.beginJoin(entry) },
    )
}

@Composable
private fun ConfirmPhase(
    code: String,
    onConfirm: () -> Unit,
) {
    Body(stringResource(R.string.sync_link_compare))
    LedgerLabel(stringResource(R.string.sync_link_code_label))
    Text(text = code, style = WhelkTheme.type.title(28), color = WhelkTheme.colors.foreground)
    AccentButton(label = stringResource(R.string.sync_link_codes_match), onClick = onConfirm)
}

@Composable
private fun DonePhase(onDone: () -> Unit) {
    Body(stringResource(R.string.sync_link_done))
    AccentButton(label = stringResource(R.string.sync_link_finish), onClick = onDone)
}

@Composable
private fun FailedPhase(
    reason: SyncLinkPhase.Reason,
    onRetry: () -> Unit,
) {
    val message =
        when (reason) {
            SyncLinkPhase.Reason.NO_SERVER -> stringResource(R.string.sync_link_no_server)
            SyncLinkPhase.Reason.NO_KEY -> stringResource(R.string.sync_link_no_key)
            SyncLinkPhase.Reason.CRYPTO -> stringResource(R.string.sync_link_crypto)
            SyncLinkPhase.Reason.OUT_OF_ORDER -> stringResource(R.string.sync_link_out_of_order)
            SyncLinkPhase.Reason.TIMED_OUT -> stringResource(R.string.sync_link_timed_out)
            SyncLinkPhase.Reason.TRANSPORT -> stringResource(R.string.sync_link_transport)
        }
    Text(text = message, style = WhelkTheme.type.ui(15), color = WhelkTheme.colors.failure)
    OutlineButton(label = stringResource(R.string.sync_link_start_over), onClick = onRetry)
}

@Composable
private fun Body(text: String) {
    Text(text = text, style = WhelkTheme.type.ui(15), color = WhelkTheme.colors.foreground)
}
