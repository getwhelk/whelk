package app.whelk.ui

import android.text.format.DateUtils
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import app.whelk.R
import app.whelk.ui.components.StatusDot
import app.whelk.ui.theme.WhelkSpacing
import app.whelk.ui.theme.WhelkTheme
import app.whelk.whelk
import uniffi.whelk_core.SyncPhase
import uniffi.whelk_core.SyncStatus

@Composable
private fun phaseColor(phase: SyncPhase): Color =
    when (phase) {
        SyncPhase.STOPPED -> WhelkTheme.colors.secondary
        SyncPhase.IDLE -> WhelkTheme.colors.success
        SyncPhase.SYNCING -> WhelkTheme.colors.secondary
        SyncPhase.OFFLINE -> WhelkTheme.colors.secondary
        SyncPhase.ERROR -> WhelkTheme.colors.failure
    }

@Composable
private fun phaseLabel(status: SyncStatus): String =
    when (status.phase) {
        SyncPhase.STOPPED -> stringResource(R.string.sync_status_off)
        SyncPhase.IDLE -> stringResource(R.string.sync_status_up_to_date)
        SyncPhase.SYNCING -> stringResource(R.string.sync_status_syncing)
        SyncPhase.OFFLINE -> stringResource(R.string.sync_status_offline)
        SyncPhase.ERROR -> status.error ?: stringResource(R.string.sync_status_no_key)
    }

@Composable
fun SyncStatusSummary(
    status: SyncStatus,
    modifier: Modifier = Modifier,
) {
    val label = phaseLabel(status)
    Column(
        modifier,
        verticalArrangement = Arrangement.spacedBy(WhelkSpacing.tight),
    ) {
        Row(
            horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.small),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            StatusDot(phaseColor(status.phase))
            Text(
                text = label,
                style = WhelkTheme.type.ui(15),
                color =
                    if (status.phase == SyncPhase.ERROR) {
                        WhelkTheme.colors.failure
                    } else {
                        WhelkTheme.colors.foreground
                    },
            )
        }
        Text(
            text = lastSyncedLabel(status.lastSyncedAtSecs),
            style = WhelkTheme.type.ui(13),
            color = WhelkTheme.colors.secondary,
        )
        if (status.pendingToSend > 0u) {
            Text(
                text = stringResource(R.string.sync_pending_send, status.pendingToSend.toInt()),
                style = WhelkTheme.type.ui(13),
                color = WhelkTheme.colors.secondary,
            )
        }
    }
}

@Composable
private fun lastSyncedLabel(secs: Long?): String =
    if (secs == null) {
        stringResource(R.string.sync_last_synced_never)
    } else {
        val relative =
            DateUtils
                .getRelativeTimeSpanString(
                    secs * 1000,
                    System.currentTimeMillis(),
                    DateUtils.MINUTE_IN_MILLIS,
                ).toString()
        stringResource(R.string.sync_last_synced, relative)
    }

@Composable
fun SyncIndicator(modifier: Modifier = Modifier) {
    val context = LocalContext.current
    val container = remember { context.whelk }
    val enabled by container.settings.syncEnabled.collectAsStateWithLifecycle()
    val status by container.sync.status.collectAsStateWithLifecycle()
    if (!enabled) return
    val label = phaseLabel(status)
    Row(
        modifier.padding(start = WhelkSpacing.small),
        horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.tight),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        StatusDot(phaseColor(status.phase), description = label)
        if (status.pendingToSend > 0u) {
            Text(
                text = status.pendingToSend.toInt().toString(),
                style = WhelkTheme.type.label(10),
                color = WhelkTheme.colors.secondary,
            )
        }
    }
}
