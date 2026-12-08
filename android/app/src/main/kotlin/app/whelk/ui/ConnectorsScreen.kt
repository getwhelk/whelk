package app.whelk.ui

import androidx.annotation.StringRes
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.Switch
import androidx.compose.material3.SwitchDefaults
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.RectangleShape
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import app.whelk.R
import app.whelk.core.adapter.WhelkHubAdapter.BroughtConnector
import app.whelk.core.adapter.WhelkHubAdapter.BroughtConnectors
import app.whelk.core.adapter.WhelkHubAdapter.ConnectorInfo
import app.whelk.core.adapter.WhelkHubAdapter.NamedMcpServer
import app.whelk.ui.components.AccentButton
import app.whelk.ui.components.HairlineDivider
import app.whelk.ui.components.LedgerLabel
import app.whelk.ui.components.ManagedNotice
import app.whelk.ui.components.OutlineButton
import app.whelk.ui.components.PluginBoundaryBadge
import app.whelk.ui.components.SealPill
import app.whelk.ui.components.StatusDot
import app.whelk.ui.components.TextLink
import app.whelk.ui.theme.WhelkSpacing
import app.whelk.ui.theme.WhelkTheme
import uniffi.whelk_core.ConnectorEgress
import uniffi.whelk_core.connectorEgressHosts

@Composable
fun ConnectorsScreen(
    connectors: List<ConnectorInfo>,
    mcpServers: List<NamedMcpServer>,
    brought: BroughtConnectors,
    catalogFailed: Boolean,
    readOnly: Boolean = false,
    presetLeftOff: Set<String>,
    presetNotOffered: List<String>,
    toggleError: String?,
    onToggle: (String, Boolean) -> Unit,
    onDismissError: () -> Unit,
    onSignIn: (String) -> Unit,
    onAccess: (String, String) -> Unit,
    authUrl: String?,
    onDismissAuthUrl: () -> Unit,
    onBack: () -> Unit,
    onRetry: () -> Unit = {},
    modifier: Modifier = Modifier,
    managedBy: String? = null,
) {
    var detail by remember { mutableStateOf<ConnectorInfo?>(null) }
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
                text = stringResource(R.string.connectors_title),
                style = WhelkTheme.type.ui(20),
                color = WhelkTheme.colors.foreground,
            )
            TextLink(text = stringResource(R.string.done), onClick = onBack)
        }
        HairlineDivider()
        if (managedBy != null) {
            ManagedNotice(stringResource(R.string.policy_managed_connectors, managedBy), tag = "connectors-managed")
            HairlineDivider()
        }

        if (connectors.isEmpty() && brought.brought.isEmpty() && mcpServers.isEmpty()) {
            Column(
                Modifier.fillMaxWidth().padding(WhelkSpacing.gutter),
                verticalArrangement = Arrangement.Center,
                horizontalAlignment = Alignment.CenterHorizontally,
            ) {
                Text(
                    text =
                        stringResource(
                            if (catalogFailed) {
                                R.string.connectors_load_failed
                            } else {
                                R.string.connectors_none
                            },
                        ),
                    style = WhelkTheme.type.ui(17),
                    color = WhelkTheme.colors.foreground,
                )
                if (catalogFailed) {
                    OutlineButton(
                        label = stringResource(R.string.turn_retry),
                        onClick = onRetry,
                        modifier = Modifier.padding(top = WhelkSpacing.small),
                    )
                }
            }
            return@Column
        }

        if (authUrl != null) {
            val clipboard = LocalClipboardManager.current
            Dialog(onDismissRequest = onDismissAuthUrl) {
                Column(
                    Modifier
                        .background(WhelkTheme.colors.surface)
                        .border(WhelkSpacing.hairline, WhelkTheme.colors.hairline, RectangleShape)
                        .padding(WhelkSpacing.large),
                    verticalArrangement = Arrangement.spacedBy(WhelkSpacing.medium),
                ) {
                    LedgerLabel(stringResource(R.string.connector_auth_url_title))
                    Text(
                        text = stringResource(R.string.connector_auth_url_body),
                        style = WhelkTheme.type.ui(13),
                        color = WhelkTheme.colors.foreground,
                    )
                    Text(
                        text = authUrl,
                        style = WhelkTheme.type.data(13),
                        color = WhelkTheme.colors.foreground,
                    )
                    Row(horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.medium)) {
                        AccentButton(
                            label = stringResource(R.string.connector_auth_url_copy),
                            onClick = {
                                clipboard.setText(AnnotatedString(authUrl))
                                onDismissAuthUrl()
                            },
                        )
                        OutlineButton(
                            label = stringResource(R.string.done),
                            onClick = onDismissAuthUrl,
                        )
                    }
                }
            }
        }

        detail?.let { connector ->
            ConnectorDetailDialog(
                connector = connector,
                askedForByPreset = connector.id in presetLeftOff,
                readOnly = readOnly,
                onSignIn = { onSignIn(connector.id) },
                onAccess = { onAccess(connector.id, it) },
                onDismiss = { detail = null },
            )
        }

        LazyColumn(
            Modifier.weight(1f),
            contentPadding =
                androidx.compose.foundation.layout.PaddingValues(
                    horizontal = WhelkSpacing.large,
                    vertical = WhelkSpacing.medium,
                ),
            verticalArrangement = Arrangement.spacedBy(WhelkSpacing.medium),
        ) {
            if (catalogFailed) {
                item { Warning(stringResource(R.string.connectors_catalog_failed)) }
            }
            if (toggleError != null) {
                item {
                    Column(
                        Modifier.clickable(onClick = onDismissError, role = Role.Button),
                        verticalArrangement = Arrangement.spacedBy(2.dp),
                    ) {
                        Warning(toggleError)
                        Text(
                            text = stringResource(R.string.dismiss),
                            style = WhelkTheme.type.ui(13),
                            color = WhelkTheme.colors.accent,
                        )
                    }
                }
            }
            if (readOnly) {
                item {
                    Text(
                        text = stringResource(R.string.connectors_read_only),
                        style = WhelkTheme.type.ui(13),
                        color = WhelkTheme.colors.foreground,
                    )
                }
            }
            if (connectors.isNotEmpty()) {
                item { LedgerLabel(stringResource(R.string.connectors_title)) }
                items(connectors.size) { index ->
                    val connector = connectors[index]
                    ConnectorRow(
                        connector = connector,
                        askedForByPreset = connector.id in presetLeftOff,
                        readOnly = readOnly,
                        onToggle = { onToggle(connector.id, it) },
                        onDetail = { detail = connector },
                    )
                }
                if (!readOnly) {
                    item {
                        Column(verticalArrangement = Arrangement.spacedBy(WhelkSpacing.small)) {
                            Text(
                                text = stringResource(R.string.connectors_footer),
                                style = WhelkTheme.type.ui(13),
                                color = WhelkTheme.colors.foreground,
                            )
                            if (presetNotOffered.isNotEmpty()) {
                                Text(
                                    text =
                                        stringResource(
                                            R.string.connectors_preset_not_offered,
                                            presetNotOffered.joinToString(", "),
                                        ),
                                    style = WhelkTheme.type.ui(13),
                                    color = WhelkTheme.colors.foreground,
                                )
                            }
                        }
                    }
                }
            }
            if (mcpServers.isNotEmpty()) {
                item { LedgerLabel(stringResource(R.string.connectors_mcp_title)) }
                items(mcpServers.size) { index -> McpServerRow(mcpServers[index]) }
                item {
                    Text(
                        text = stringResource(R.string.connectors_mcp_footer),
                        style = WhelkTheme.type.ui(13),
                        color = WhelkTheme.colors.foreground,
                    )
                }
            }
            val gatewayServers = brought.brought.withIndex().filter { it.value.tier == null }
            val plugins = brought.brought.withIndex().filter { it.value.tier != null }
            if (gatewayServers.isNotEmpty()) {
                item { LedgerLabel(stringResource(R.string.connectors_brought_title)) }
                items(gatewayServers) { (index, server) ->
                    BroughtConnectorRow(server, index)
                }
                item {
                    Column(verticalArrangement = Arrangement.spacedBy(WhelkSpacing.small)) {
                        Text(
                            text = stringResource(R.string.connectors_brought_footer),
                            style = WhelkTheme.type.ui(13),
                            color = WhelkTheme.colors.foreground,
                        )
                        if (!brought.gatewayEnabled) {
                            Warning(stringResource(R.string.connectors_gateway_off))
                        }
                    }
                }
            }
            if (plugins.isNotEmpty()) {
                item { LedgerLabel(stringResource(R.string.connectors_plugins_title)) }
                items(plugins) { (index, server) ->
                    BroughtConnectorRow(server, index)
                }
                item {
                    Text(
                        text = stringResource(R.string.connectors_plugins_footer),
                        style = WhelkTheme.type.ui(13),
                        color = WhelkTheme.colors.foreground,
                    )
                }
            }
        }
    }
}

@Composable
private fun Warning(text: String) {
    Row(
        Modifier.fillMaxWidth(),
        horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.small),
    ) {
        StatusDot(
            color = WhelkTheme.colors.accent,
            modifier = Modifier.padding(top = 5.dp),
        )
        Text(
            text = text,
            style = WhelkTheme.type.ui(13),
            color = WhelkTheme.colors.foreground,
        )
    }
}

@Composable
private fun ConnectorRow(
    connector: ConnectorInfo,
    askedForByPreset: Boolean,
    readOnly: Boolean,
    onToggle: (Boolean) -> Unit,
    onDetail: () -> Unit,
) {
    Row(
        Modifier.fillMaxWidth().testTag("connector-row-${connector.id}"),
        horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.medium),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
            Text(
                text = connector.displayName,
                style = WhelkTheme.type.ui(15),
                color = WhelkTheme.colors.foreground,
            )
            if (connector.badged) {
                Text(
                    text = stringResource(R.string.connector_leaves_your_network),
                    style = WhelkTheme.type.ui(12),
                    color = WhelkTheme.colors.foreground,
                )
            }
            connectorReachText(connector.egress)?.let { reach ->
                Text(
                    text =
                        if (reach.hosts != null) {
                            stringResource(reach.label, reach.hosts)
                        } else {
                            stringResource(reach.label)
                        },
                    style = WhelkTheme.type.ui(12),
                    color = WhelkTheme.colors.secondary,
                    modifier = Modifier.testTag("connector-reach-${connector.id}"),
                )
            }
            if (askedForByPreset) {
                Text(
                    text =
                        stringResource(
                            if (connector.badged) {
                                R.string.connector_preset_left_off
                            } else {
                                R.string.connector_preset_did_not_take
                            },
                        ),
                    style = WhelkTheme.type.ui(12),
                    color = WhelkTheme.colors.foreground,
                    modifier = Modifier.testTag("connector-preset-left-off-${connector.id}"),
                )
            }
        }
        TextLink(
            text = stringResource(R.string.connector_details),
            onClick = onDetail,
            modifier = Modifier.testTag("connector-details-${connector.id}"),
            size = 13,
        )
        if (!readOnly) {
            Switch(
                checked = connector.enabled,
                onCheckedChange = onToggle,
                modifier = Modifier.testTag("connector-toggle-${connector.id}"),
                colors =
                    SwitchDefaults.colors(
                        checkedTrackColor = WhelkTheme.colors.seal,
                        checkedThumbColor = WhelkTheme.colors.sealText,
                        uncheckedTrackColor = WhelkTheme.colors.surface,
                        uncheckedThumbColor = WhelkTheme.colors.secondary,
                        uncheckedBorderColor = WhelkTheme.colors.hairlineEmphasis,
                    ),
            )
        }
    }
}

@Composable
private fun ConnectorDetailDialog(
    connector: ConnectorInfo,
    askedForByPreset: Boolean,
    readOnly: Boolean,
    onSignIn: () -> Unit,
    onAccess: (String) -> Unit,
    onDismiss: () -> Unit,
) {
    Dialog(onDismissRequest = onDismiss) {
        Column(
            Modifier
                .background(WhelkTheme.colors.surface)
                .border(WhelkSpacing.hairline, WhelkTheme.colors.hairline, RectangleShape)
                .padding(WhelkSpacing.large)
                .testTag("connector-detail-${connector.id}"),
            verticalArrangement = Arrangement.spacedBy(WhelkSpacing.medium),
        ) {
            Text(
                text = connector.displayName,
                style = WhelkTheme.type.ui(17),
                color = WhelkTheme.colors.foreground,
            )
            if (connector.badged) {
                Text(
                    text = stringResource(R.string.connector_leaves_your_network),
                    style = WhelkTheme.type.ui(13),
                    color = WhelkTheme.colors.foreground,
                )
            }
            connectorReachText(connector.egress)?.let { reach ->
                Text(
                    text =
                        if (reach.hosts != null) {
                            stringResource(reach.label, reach.hosts)
                        } else {
                            stringResource(reach.label)
                        },
                    style = WhelkTheme.type.ui(13),
                    color = WhelkTheme.colors.secondary,
                    modifier = Modifier.testTag("connector-detail-reach-${connector.id}"),
                )
                Text(
                    text = stringResource(reach.sentence),
                    style = WhelkTheme.type.ui(13),
                    color = WhelkTheme.colors.foreground,
                )
            }
            Text(
                text = authSentence(connector.auth),
                style = WhelkTheme.type.ui(13),
                color = WhelkTheme.colors.foreground,
            )
            if (!readOnly && (connector.auth == "needs_auth" || connector.auth == "error")) {
                TextLink(
                    text = stringResource(R.string.connector_sign_in),
                    onClick = onSignIn,
                    size = 13,
                )
            }
            if (!readOnly) {
                connector.access?.let { access -> AccessChoice(connector.id, access, onAccess) }
            }
            if (askedForByPreset) {
                Text(
                    text =
                        stringResource(
                            if (connector.badged) {
                                R.string.connector_preset_left_off
                            } else {
                                R.string.connector_preset_did_not_take
                            },
                        ),
                    style = WhelkTheme.type.ui(13),
                    color = WhelkTheme.colors.foreground,
                )
            }
            OutlineButton(label = stringResource(R.string.done), onClick = onDismiss)
        }
    }
}

@Composable
private fun McpServerRow(server: NamedMcpServer) {
    Column(
        Modifier.fillMaxWidth().testTag("mcp-server-${server.name}"),
        verticalArrangement = Arrangement.spacedBy(2.dp),
    ) {
        Row(
            Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(
                text = server.name,
                style = WhelkTheme.type.data(15),
                color = WhelkTheme.colors.foreground,
            )
            Text(
                text =
                    stringResource(
                        if (server.healthy) {
                            R.string.connectors_mcp_on
                        } else {
                            R.string.connectors_mcp_off
                        },
                    ),
                style = WhelkTheme.type.ui(12),
                color = WhelkTheme.colors.secondary,
            )
        }
        server.problem?.let {
            Text(
                text = it,
                style = WhelkTheme.type.ui(12),
                color = WhelkTheme.colors.foreground,
            )
        }
    }
}

@Composable
private fun AccessChoice(
    id: String,
    access: String,
    onAccess: (String) -> Unit,
) {
    Row(horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.medium)) {
        Text(
            text = stringResource(R.string.connector_access),
            style = WhelkTheme.type.ui(12),
            color = WhelkTheme.colors.secondary,
        )
        listOf("read" to R.string.connector_access_read, "write" to R.string.connector_access_write)
            .forEach { (value, label) ->
                val chosen = value == access
                if (chosen) {
                    Text(
                        text = stringResource(label),
                        style = WhelkTheme.type.ui(12),
                        color = WhelkTheme.colors.foreground,
                        modifier = Modifier.testTag("connector-access-$value-$id"),
                    )
                } else {
                    TextLink(
                        text = stringResource(label),
                        onClick = { onAccess(value) },
                        modifier = Modifier.testTag("connector-access-$value-$id"),
                        size = 12,
                    )
                }
            }
    }
    Text(
        text = stringResource(R.string.connector_access_note),
        style = WhelkTheme.type.ui(12),
        color = WhelkTheme.colors.foreground,
    )
}

@Composable
private fun authSentence(auth: String): String =
    when (auth) {
        "not_required" -> stringResource(R.string.connector_auth_not_required)
        "connected" -> stringResource(R.string.connector_auth_connected)
        "needs_auth" -> stringResource(R.string.connector_auth_needs_auth)
        "needs_setup" -> stringResource(R.string.connector_auth_needs_setup)
        "error" -> stringResource(R.string.connector_auth_error)
        else -> stringResource(R.string.connector_auth_unknown, auth)
    }

@Composable
private fun BroughtConnectorRow(
    server: BroughtConnector,
    index: Int,
) {
    Column(
        Modifier.fillMaxWidth().testTag("brought-connector-$index"),
        verticalArrangement = Arrangement.spacedBy(4.dp),
    ) {
        Row(
            Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(
                text = server.id,
                style = WhelkTheme.type.data(15),
                color = WhelkTheme.colors.foreground,
            )
            val tierLabel =
                when (server.tier) {
                    "unsigned" -> stringResource(R.string.connector_tier_unsigned)
                    "community" -> stringResource(R.string.connector_tier_community)
                    "verified" -> stringResource(R.string.connector_tier_verified)
                    else -> null
                }
            if (tierLabel != null) {
                SealPill(tierLabel)
            } else if (!server.verified) {
                SealPill(stringResource(R.string.connector_unverified))
            }
        }
        PluginBoundaryBadge(server.boundary)
        Reach(server)
        server.refusal?.let { Warning(it) }
    }
}

@Composable
private fun Reach(server: BroughtConnector) {
    when (server.transport) {
        BroughtConnector.Transport.REMOTE ->
            if (server.reaches != null) {
                Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
                    Text(
                        text = stringResource(R.string.connector_reaches_host),
                        style = WhelkTheme.type.ui(12),
                        color = WhelkTheme.colors.secondary,
                    )
                    Text(
                        text = server.reaches!!,
                        style = WhelkTheme.type.data(13),
                        color = WhelkTheme.colors.foreground,
                    )
                }
            } else {
                Warning(stringResource(R.string.connector_host_unreadable))
            }

        BroughtConnector.Transport.STDIO ->
            Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
                server.program?.let { program ->
                    Row(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                        Text(
                            text = stringResource(R.string.connector_runs_on_the_hub),
                            style = WhelkTheme.type.ui(12),
                            color = WhelkTheme.colors.secondary,
                        )
                        Text(
                            text = program,
                            style = WhelkTheme.type.data(13),
                            color = WhelkTheme.colors.foreground,
                        )
                    }
                }
                Warning(stringResource(R.string.connector_unbounded))
            }

        BroughtConnector.Transport.UNKNOWN ->
            Text(
                text = stringResource(R.string.connector_unknown_transport),
                style = WhelkTheme.type.ui(12),
                color = WhelkTheme.colors.foreground,
            )
    }
}

data class ConnectorReachText(
    @StringRes val label: Int,
    @StringRes val sentence: Int,
    val hosts: String? = null,
)

fun connectorReachText(egress: ConnectorEgress): ConnectorReachText? =
    when (egress) {
        is ConnectorEgress.Declared ->
            ConnectorReachText(
                R.string.connector_reach_declared,
                R.string.connector_reach_declared_sentence,
                connectorEgressHosts(egress),
            )
        ConnectorEgress.Configured ->
            ConnectorReachText(R.string.connector_reach_configured, R.string.connector_reach_configured_sentence)
        ConnectorEgress.CallerNamed ->
            ConnectorReachText(R.string.connector_reach_caller_named, R.string.connector_reach_caller_named_sentence)
        ConnectorEgress.NoHost ->
            ConnectorReachText(R.string.connector_reach_none, R.string.connector_reach_none_sentence)
        ConnectorEgress.Unknown -> null
    }
