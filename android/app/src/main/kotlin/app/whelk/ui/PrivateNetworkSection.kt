package app.whelk.ui

import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import app.whelk.core.net.OverlayEnrollment
import app.whelk.core.net.overlayProblem
import app.whelk.core.storage.ServerKind
import app.whelk.net.OverlayConsent
import app.whelk.net.OverlayTunnel
import app.whelk.ui.components.HairlineDivider
import app.whelk.ui.components.LedgerLabel
import app.whelk.ui.components.OutlineButton
import app.whelk.ui.theme.WhelkSpacing
import app.whelk.ui.theme.WhelkTheme
import app.whelk.whelk
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.whelk_core.overlayPublicKeyFor
import app.whelk.core.R as CoreR

@Composable
fun PrivateNetworkSection(modifier: Modifier = Modifier) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val container = remember { context.whelk }
    val tunnel = remember { OverlayTunnel(context) }

    val off = stringResource(CoreR.string.net_off)
    val consentRefused = stringResource(CoreR.string.net_consent_refused)
    val consentWanted = stringResource(CoreR.string.net_consent_wanted)
    var resting by remember { mutableStateOf<Pair<String, String>?>(null) }
    val joined =
        stringResource(CoreR.string.net_joined, resting?.first.orEmpty(), resting?.second.orEmpty())

    var said by remember { mutableStateOf(off) }

    LaunchedEffect(Unit) {
        resting = withContext(Dispatchers.IO) { restingParts(container, tunnel) }
    }
    LaunchedEffect(resting) {
        if (resting != null) said = joined
    }
    var working by remember { mutableStateOf(false) }

    fun joinNow() {
        working = true
        scope.launch {
            said = withContext(Dispatchers.IO) { join(context, container, tunnel) }
            working = false
        }
    }

    val consent =
        rememberLauncherForActivityResult(ActivityResultContracts.StartActivityForResult()) { answer ->
            if (answer.resultCode == android.app.Activity.RESULT_OK) {
                joinNow()
            } else {
                said = consentRefused
                working = false
            }
        }

    LedgerLabel(stringResource(CoreR.string.net_title), Modifier.padding(WhelkSpacing.large))
    HairlineDivider()
    Column(modifier.padding(WhelkSpacing.large)) {
        Text(
            text = stringResource(CoreR.string.net_explains),
            style = WhelkTheme.type.ui(13),
            color = WhelkTheme.colors.secondary,
        )
        Spacer(Modifier.height(WhelkSpacing.small))
        Text(
            text = stringResource(CoreR.string.net_tailscale_collides),
            style = WhelkTheme.type.ui(13),
            color = WhelkTheme.colors.secondary,
        )
        Spacer(Modifier.height(WhelkSpacing.small))
        Text(text = said, style = WhelkTheme.type.ui(13), color = WhelkTheme.colors.foreground)
        Spacer(Modifier.height(WhelkSpacing.small))
        Row {
            OutlineButton(
                label = stringResource(CoreR.string.net_join),
                onClick = {
                    val ask = OverlayConsent.intentIfWanted(context)
                    if (ask == null) {
                        joinNow()
                    } else {
                        working = true
                        said = consentWanted
                        consent.launch(ask)
                    }
                },
                enabled = !working,
            )
            Spacer(Modifier.width(WhelkSpacing.small))
            OutlineButton(
                label = stringResource(CoreR.string.net_leave),
                onClick = {
                    working = true
                    scope.launch {
                        said = withContext(Dispatchers.IO) { leave(context, container, tunnel) }
                        working = false
                    }
                },
                enabled = !working,
            )
            Spacer(Modifier.width(WhelkSpacing.small))
            OutlineButton(
                label = stringResource(CoreR.string.net_open),
                onClick = {
                    working = true
                    scope.launch {
                        said = withContext(Dispatchers.IO) { openPort(context, container) }
                        working = false
                    }
                },
                enabled = !working,
            )
        }
    }
}

private fun restingParts(
    container: app.whelk.AppContainer,
    tunnel: OverlayTunnel,
): Pair<String, String>? {
    if (!tunnel.isUp()) return null
    return container.overlay.address() to
        container.overlay
            .invite()
            ?.endpoint
            .orEmpty()
}

private suspend fun whelkServer(container: app.whelk.AppContainer) =
    container.servers.all().firstOrNull { it.kind == ServerKind.WHELK_DAEMON }

private suspend fun join(
    context: android.content.Context,
    container: app.whelk.AppContainer,
    tunnel: OverlayTunnel,
): String {
    val server = whelkServer(container) ?: return context.getString(CoreR.string.net_no_server)
    val token = container.secrets.apiKey(server.id)
    val device = container.overlay.deviceId()
    val privateKey = container.overlay.privateKey()
    val publicKey =
        runCatching { overlayPublicKeyFor(privateKey) }.getOrNull()
            ?: return context.getString(CoreR.string.net_key_unreadable)
    return OverlayEnrollment
        .enroll(server.baseUrl, token, device, publicKey)
        .fold(
            onSuccess = { enrollment ->
                val config =
                    uniffi.whelk_core
                        .overlayClientConfigFor(
                            enrollment.address,
                            enrollment.serverPublicKey,
                            enrollment.serverEndpoint,
                            uniffi.whelk_core.overlayReachFromWire(enrollment.reach),
                        ).replaceFirst(
                            "[Interface]\n",
                            "[Interface]\nPrivateKey = $privateKey\n",
                        )
                tunnel
                    .bringUp(config)
                    .fold(
                        onSuccess = {
                            container.overlay.remember(enrollment.address)
                            container.overlay.keepInvite(
                                uniffi.whelk_core.OverlayInvite(
                                    enrollment.serverEndpoint,
                                    enrollment.serverPublicKey,
                                    enrollment.reach,
                                ),
                            )
                            context.getString(
                                CoreR.string.net_joined,
                                enrollment.address,
                                enrollment.serverEndpoint,
                            )
                        },
                        onFailure = {
                            OverlayEnrollment.leave(server.baseUrl, token, device)
                            context.getString(CoreR.string.net_tunnel_refused)
                        },
                    )
            },
            onFailure = { it.overlayProblem().userMessage(context) },
        )
}

private suspend fun leave(
    context: android.content.Context,
    container: app.whelk.AppContainer,
    tunnel: OverlayTunnel,
): String {
    val server = whelkServer(container) ?: return context.getString(CoreR.string.net_no_server)
    tunnel.takeDown()
    return OverlayEnrollment
        .leave(server.baseUrl, container.secrets.apiKey(server.id), container.overlay.deviceId())
        .fold(
            onSuccess = {
                container.overlay.forget()
                context.getString(CoreR.string.net_off)
            },
            onFailure = { it.overlayProblem().userMessage(context) },
        )
}

private suspend fun openPort(
    context: android.content.Context,
    container: app.whelk.AppContainer,
): String {
    val server = whelkServer(container) ?: return context.getString(CoreR.string.net_no_server)
    return OverlayEnrollment
        .openPort(server.baseUrl, container.secrets.apiKey(server.id))
        .fold(
            onSuccess = { context.getString(CoreR.string.net_port_opened, it.how, it.port) },
            onFailure = { it.overlayProblem().userMessage(context) },
        )
}
