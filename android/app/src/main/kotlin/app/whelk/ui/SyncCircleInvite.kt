package app.whelk.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import app.whelk.R
import app.whelk.core.adapter.SyncClient
import app.whelk.core.storage.ServerKind
import app.whelk.core.storage.SyncKey
import app.whelk.ui.components.AccentButton
import app.whelk.ui.components.LedgerLabel
import app.whelk.ui.components.OutlineButton
import app.whelk.ui.theme.WhelkSpacing
import app.whelk.ui.theme.WhelkTheme
import app.whelk.whelk

@Composable
fun SyncCircleInvite(
    onSyncLink: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val context = LocalContext.current
    val container = remember { context.whelk }
    val enabled by container.settings.syncEnabled.collectAsStateWithLifecycle()
    val dismissed by container.settings.syncInviteDismissed.collectAsStateWithLifecycle()
    val servers by container.servers.servers().collectAsStateWithLifecycle(emptyList())
    val daemon = servers.firstOrNull { it.kind == ServerKind.WHELK_DAEMON }
    var circleExists by remember { mutableStateOf<Boolean?>(null) }

    val shouldOffer = daemon != null && !enabled && !dismissed
    LaunchedEffect(daemon?.id, enabled, dismissed) {
        val target = daemon
        if (target != null && !enabled && !dismissed && circleExists == null) {
            circleExists = runCatching { SyncClient(container.secrets).activity(target) }.getOrNull()
        }
    }
    val exists = circleExists
    if (!shouldOffer || exists == null) return
    val joining = exists

    Column(
        modifier
            .fillMaxWidth()
            .padding(WhelkSpacing.large),
        verticalArrangement = Arrangement.spacedBy(WhelkSpacing.small),
    ) {
        LedgerLabel(stringResource(R.string.sync_section))
        Text(
            text = stringResource(if (joining) R.string.sync_invite_join_title else R.string.sync_invite_start_title),
            style = WhelkTheme.type.ui(15),
            color = WhelkTheme.colors.foreground,
        )
        Text(
            text = stringResource(if (joining) R.string.sync_invite_join_body else R.string.sync_invite_start_body),
            style = WhelkTheme.type.ui(13),
            color = WhelkTheme.colors.secondary,
        )
        AccentButton(
            label =
                stringResource(
                    if (joining) R.string.sync_invite_join_action else R.string.sync_invite_start_action,
                ),
            onClick = {
                if (joining) {
                    onSyncLink()
                } else {
                    if (SyncKey.load(context) == null) SyncKey.mint(context)
                    container.settings.setSyncEnabled(true)
                }
            },
        )
        OutlineButton(
            label = stringResource(R.string.sync_invite_dismiss),
            onClick = { container.settings.setSyncInviteDismissed(true) },
        )
    }
}
