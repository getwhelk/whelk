package app.whelk.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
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
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import app.whelk.AppContainer
import app.whelk.R
import app.whelk.core.storage.RecordOpenFailure
import app.whelk.ui.components.AccentButton
import app.whelk.ui.components.OutlineButton
import app.whelk.ui.theme.WhelkSpacing
import app.whelk.ui.theme.WhelkTheme

@Composable
fun DatabaseRecoveryScreen(
    failure: AppContainer.DatabaseFailure,
    onRetry: () -> Unit,
    onReset: () -> Unit,
) {
    var showingDetail by remember { mutableStateOf(false) }
    var confirmingReset by remember { mutableStateOf(false) }

    Column(
        Modifier
            .fillMaxSize()
            .background(WhelkTheme.colors.background)
            .windowInsetsPadding(WindowInsets.safeDrawing)
            .verticalScroll(rememberScrollState())
            .padding(24.dp),
        verticalArrangement = Arrangement.spacedBy(WhelkSpacing.medium),
    ) {
        Text(
            text = stringResource(R.string.record_unreadable_title),
            style = WhelkTheme.type.display(28),
            color = WhelkTheme.colors.foreground,
        )
        Text(
            text = stringResource(R.string.record_unreadable_body),
            color = WhelkTheme.colors.foreground,
        )
        Text(
            text = stringResource(adviceFor(failure.reason)),
            color = WhelkTheme.colors.foreground,
        )
        Text(
            text = failure.path,
            style = WhelkTheme.type.data(12),
            color = WhelkTheme.colors.secondary,
        )

        OutlineButton(
            label = stringResource(R.string.record_unreadable_detail),
            onClick = { showingDetail = !showingDetail },
            modifier = Modifier.testTag("database-failure-detail"),
        )
        if (showingDetail) {
            Text(
                text = failure.underlying,
                style = WhelkTheme.type.data(12),
                color = WhelkTheme.colors.secondary,
                modifier = Modifier.fillMaxWidth(),
            )
        }

        AccentButton(
            label = stringResource(R.string.record_retry),
            onClick = onRetry,
            modifier = Modifier.testTag("database-retry-button"),
        )

        if (failure.offersNewRecord) {
            if (confirmingReset) {
                Text(
                    text = stringResource(R.string.record_reset_confirm),
                    color = WhelkTheme.colors.foreground,
                )
                OutlineButton(
                    label = stringResource(R.string.record_reset_do_it),
                    onClick = onReset,
                    modifier = Modifier.testTag("database-reset-confirm-button"),
                )
                OutlineButton(
                    label = stringResource(R.string.record_reset_cancel),
                    onClick = { confirmingReset = false },
                )
            } else {
                OutlineButton(
                    label = stringResource(R.string.record_reset),
                    onClick = { confirmingReset = true },
                    modifier = Modifier.testTag("database-reset-button"),
                )
            }

            Text(
                text = stringResource(R.string.record_reset_warning),
                style = WhelkTheme.type.data(12),
                color = WhelkTheme.colors.foreground,
            )
        }
    }
}

private fun adviceFor(reason: RecordOpenFailure.Reason): Int =
    when (reason) {
        RecordOpenFailure.Reason.KEY_REJECTED -> R.string.record_key_rejected
        RecordOpenFailure.Reason.NEWER_THAN_THIS_BUILD -> R.string.record_from_newer_build
        RecordOpenFailure.Reason.NO_SPACE -> R.string.record_no_space
        RecordOpenFailure.Reason.ADOPTION_REFUSED -> R.string.record_adoption_refused
        RecordOpenFailure.Reason.FAILED -> R.string.record_unreadable_advice
    }
