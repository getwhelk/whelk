package app.whelk.ui.chat

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import app.whelk.R
import app.whelk.ui.components.HairlineDivider
import app.whelk.ui.components.OutlineButton
import app.whelk.ui.components.TextLink
import app.whelk.ui.theme.WhelkSpacing
import app.whelk.ui.theme.WhelkTheme
import java.text.DateFormat
import java.util.Date

@Composable
internal fun DevicesScreen(
    state: ChatViewModel.DevicesState,
    onBack: () -> Unit,
    onRetry: () -> Unit,
    modifier: Modifier = Modifier,
) {
    Column(
        modifier
            .fillMaxWidth()
            .background(WhelkTheme.colors.background),
    ) {
        Row(
            Modifier
                .fillMaxWidth()
                .padding(horizontal = WhelkSpacing.large, vertical = WhelkSpacing.medium),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.SpaceBetween,
        ) {
            Text(
                text = stringResource(R.string.add_to_session_devices),
                style = WhelkTheme.type.ui(20),
                color = WhelkTheme.colors.foreground,
            )
            TextLink(text = stringResource(R.string.done), onClick = onBack)
        }
        HairlineDivider()

        when (state) {
            is ChatViewModel.DevicesState.Loading ->
                message(stringResource(R.string.devices_loading))

            is ChatViewModel.DevicesState.NoServer ->
                message(stringResource(R.string.devices_no_server))

            is ChatViewModel.DevicesState.Failed ->
                Column(
                    Modifier.fillMaxWidth().padding(WhelkSpacing.gutter),
                    horizontalAlignment = Alignment.CenterHorizontally,
                ) {
                    Text(
                        text = stringResource(R.string.devices_failed),
                        style = WhelkTheme.type.ui(17),
                        color = WhelkTheme.colors.foreground,
                    )
                    OutlineButton(
                        label = stringResource(R.string.turn_retry),
                        onClick = onRetry,
                        modifier = Modifier.padding(top = WhelkSpacing.small),
                    )
                }

            is ChatViewModel.DevicesState.Loaded ->
                if (state.devices.isEmpty()) {
                    message(stringResource(R.string.devices_empty))
                } else {
                    Column(Modifier.fillMaxWidth().verticalScroll(rememberScrollState())) {
                        Text(
                            text = stringResource(R.string.devices_intro),
                            style = WhelkTheme.type.ui(13),
                            color = WhelkTheme.colors.secondary,
                            modifier = Modifier.padding(WhelkSpacing.large),
                        )
                        state.devices.forEach { device ->
                            deviceRow(device)
                            HairlineDivider()
                        }
                    }
                }
        }
    }
}

@Composable
private fun message(text: String) {
    Text(
        text = text,
        style = WhelkTheme.type.ui(17),
        color = WhelkTheme.colors.foreground,
        modifier = Modifier.padding(WhelkSpacing.gutter),
    )
}

@Composable
private fun deviceRow(device: uniffi.whelk_core.HubDevice) {
    Column(Modifier.fillMaxWidth().padding(WhelkSpacing.large)) {
        Text(
            text = stringResource(kindLabel(device.kind)),
            style = WhelkTheme.type.ui(17),
            color = WhelkTheme.colors.foreground,
        )
        Text(
            text = detail(device),
            style = WhelkTheme.type.ui(13),
            color = WhelkTheme.colors.secondary,
        )
    }
}

private fun kindLabel(kind: String): Int =
    when (kind) {
        "apns" -> R.string.device_kind_apple
        "unified_push" -> R.string.device_kind_android
        else -> R.string.device_kind_unknown
    }

private fun detail(device: uniffi.whelk_core.HubDevice): String {
    val added =
        DateFormat.getDateInstance(DateFormat.MEDIUM).format(Date(device.registeredAt * 1000L))
    return if (device.bundleId.isEmpty()) added else "${device.bundleId} · $added"
}
