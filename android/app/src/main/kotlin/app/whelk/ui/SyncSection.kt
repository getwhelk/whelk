package app.whelk.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import app.whelk.R
import app.whelk.core.adapter.AdapterError
import app.whelk.core.adapter.AdapterException
import app.whelk.core.adapter.SyncClient
import app.whelk.core.storage.DeviceKey
import app.whelk.core.storage.ServerKind
import app.whelk.core.storage.SyncKey
import app.whelk.core.sync.SyncEngine
import app.whelk.core.sync.SyncFold
import app.whelk.core.sync.SyncKeyInvalidException
import app.whelk.sync.PrefsSyncMarkers
import app.whelk.ui.components.HairlineDivider
import app.whelk.ui.components.LedgerLabel
import app.whelk.ui.components.LedgerRow
import app.whelk.ui.components.OutlineButton
import app.whelk.ui.components.SealPill
import app.whelk.ui.theme.WhelkSpacing
import app.whelk.ui.theme.WhelkTheme
import app.whelk.whelk
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.whelk_core.devicePublicKey

@Composable
fun SyncSection(
    onLinkDevice: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val context = LocalContext.current
    val container = remember { context.whelk }
    val scope = rememberCoroutineScope()
    val enabled by container.settings.syncEnabled.collectAsStateWithLifecycle()
    val servers by container.servers.servers().collectAsStateWithLifecycle(emptyList())
    val hasServer = servers.any { it.kind == ServerKind.WHELK_DAEMON }
    val syncStatus by container.sync.status.collectAsStateWithLifecycle()

    var status by remember { mutableStateOf<String?>(null) }
    var syncing by remember { mutableStateOf(false) }

    val syncedNow = stringResource(R.string.sync_now_done)
    val syncFailed = stringResource(R.string.sync_now_failed)
    val syncNoKey = stringResource(R.string.sync_now_no_key)

    LedgerLabel(stringResource(R.string.sync_section), Modifier.padding(WhelkSpacing.large))
    HairlineDivider()
    Column(
        modifier.padding(WhelkSpacing.large),
        verticalArrangement = Arrangement.spacedBy(WhelkSpacing.small),
    ) {
        Text(
            text = stringResource(R.string.sync_explain),
            style = WhelkTheme.type.ui(15),
            color = WhelkTheme.colors.foreground,
        )
        Text(
            text = stringResource(R.string.sync_key_note),
            style = WhelkTheme.type.ui(13),
            color = WhelkTheme.colors.foreground,
        )
        if (!hasServer) {
            Text(
                text = stringResource(R.string.sync_needs_server),
                style = WhelkTheme.type.ui(13),
                color = WhelkTheme.colors.foreground,
            )
        }
    }
    LedgerRow(
        selected = false,
        onClick =
            if (hasServer) {
                {
                    if (!enabled && SyncKey.load(context) == null) SyncKey.mint(context)
                    container.settings.setSyncEnabled(!enabled)
                }
            } else {
                null
            },
        role = Role.Switch,
        checked = enabled,
    ) {
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
            Text(
                text = stringResource(R.string.sync_toggle_label),
                style = WhelkTheme.type.ui(17),
                color = if (hasServer) WhelkTheme.colors.foreground else WhelkTheme.colors.secondary,
                modifier = Modifier.weight(1f),
            )
            if (enabled && hasServer) SealPill(stringResource(R.string.sync_on))
        }
    }
    HairlineDivider()
    if (hasServer) {
        Column(
            Modifier.padding(WhelkSpacing.large),
            verticalArrangement = Arrangement.spacedBy(WhelkSpacing.small),
        ) {
            Row(horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.small)) {
                OutlineButton(
                    label = stringResource(R.string.sync_link_device),
                    onClick = onLinkDevice,
                )
                if (enabled) {
                    OutlineButton(
                        label = stringResource(R.string.sync_now),
                        enabled = !syncing,
                        onClick = {
                            syncing = true
                            status = null
                            scope.launch {
                                status =
                                    runSyncNow(
                                        container = container,
                                        okMessage = syncedNow,
                                        noKeyMessage = syncNoKey,
                                        failedMessage = syncFailed,
                                    )
                                syncing = false
                            }
                        },
                    )
                }
            }
            status?.let {
                Text(text = it, style = WhelkTheme.type.ui(13), color = WhelkTheme.colors.foreground)
            }
            if (enabled) {
                SyncStatusSummary(syncStatus)
            }
        }
        HairlineDivider()
    }
}

private suspend fun runSyncNow(
    container: app.whelk.AppContainer,
    okMessage: String,
    noKeyMessage: String,
    failedMessage: String,
): String {
    val server =
        container.servers.all().firstOrNull { it.kind == ServerKind.WHELK_DAEMON }
            ?: return failedMessage
    val key = SyncKey.load(container.appContext) ?: return noKeyMessage
    val seed = DeviceKey.loadOrCreate(container.appContext) ?: return failedMessage
    val device = devicePublicKey(seed) ?: return failedMessage
    val fold = SyncFold(container.conversations, SyncEngine(SyncClient(container.secrets)), container.fieldSync)
    return try {
        withContext(Dispatchers.IO) {
            fold.syncAll(server, key, device, PrefsSyncMarkers(container.appContext))
        }
        okMessage
    } catch (_: SyncKeyInvalidException) {
        noKeyMessage
    } catch (thrown: AdapterException) {
        syncFailureSentence(container.appContext, syncFailureKind(thrown.error), server.baseUrl, failedMessage)
    } catch (cancelled: kotlinx.coroutines.CancellationException) {
        throw cancelled
    } catch (thrown: Exception) {
        syncFailureSentence(container.appContext, syncFailureKind(thrown), server.baseUrl, failedMessage)
    }
}

internal sealed interface SyncFailure {
    data object Auth : SyncFailure

    data class Status(
        val code: Int,
    ) : SyncFailure

    data object Unreachable : SyncFailure

    data object Unreadable : SyncFailure

    data class OnDevice(
        val detail: String,
    ) : SyncFailure
}

internal fun syncFailureKind(error: AdapterError): SyncFailure =
    when (error) {
        is AdapterError.Http ->
            if (error.status == 401 || error.status == 403) {
                SyncFailure.Auth
            } else {
                SyncFailure.Status(error.status)
            }
        is AdapterError.Network,
        is AdapterError.AgentUnreachable,
        is AdapterError.ConnectivityTimeout,
        -> SyncFailure.Unreachable
        AdapterError.ServerAnswerUnreadable -> SyncFailure.Unreadable
        else -> SyncFailure.OnDevice(error.toString())
    }

internal fun syncFailureKind(thrown: Exception): SyncFailure =
    when (thrown) {
        is AdapterException -> syncFailureKind(thrown.error)
        is java.io.IOException -> SyncFailure.Unreachable
        else -> SyncFailure.OnDevice(thrown.toString())
    }

internal fun syncFailureSentence(
    context: android.content.Context,
    kind: SyncFailure,
    baseUrl: String,
    unreachable: String,
): String {
    val host =
        runCatching { java.net.URI(baseUrl).host }.getOrNull()?.takeIf { it.isNotEmpty() }
            ?: baseUrl
    return when (kind) {
        SyncFailure.Auth -> context.getString(R.string.sync_failed_auth, host)
        is SyncFailure.Status -> context.getString(R.string.sync_failed_status, host, kind.code)
        SyncFailure.Unreachable -> unreachable
        SyncFailure.Unreadable -> context.getString(R.string.sync_failed_unreadable, host)
        is SyncFailure.OnDevice -> context.getString(R.string.sync_failed_on_device, kind.detail)
    }
}
