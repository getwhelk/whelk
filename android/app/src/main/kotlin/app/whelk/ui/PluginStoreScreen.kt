package app.whelk.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.RectangleShape
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import app.whelk.R
import app.whelk.core.adapter.WhelkHubAdapter.PluginRow
import app.whelk.ui.components.AccentButton
import app.whelk.ui.components.HairlineDivider
import app.whelk.ui.components.LedgerLabel
import app.whelk.ui.components.OutlineButton
import app.whelk.ui.components.PluginBoundaryBadge
import app.whelk.ui.components.SealPill
import app.whelk.ui.components.StatusDot
import app.whelk.ui.components.TextLink
import app.whelk.ui.theme.WhelkSpacing
import app.whelk.ui.theme.WhelkTheme

@Composable
fun PluginStoreScreen(
    plugins: List<PluginRow>,
    catalogFailed: Boolean,
    busy: Set<String>,
    error: String?,
    onInstall: (String) -> Unit,
    onUninstall: (String) -> Unit,
    onDismissError: () -> Unit,
    onBack: () -> Unit,
    onRetry: () -> Unit,
    modifier: Modifier = Modifier,
) {
    var detail by remember { mutableStateOf<PluginRow?>(null) }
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
                text = stringResource(R.string.plugin_store_title),
                style = WhelkTheme.type.ui(20),
                color = WhelkTheme.colors.foreground,
            )
            TextLink(text = stringResource(R.string.done), onClick = onBack)
        }
        HairlineDivider()

        if (plugins.isEmpty()) {
            Column(
                Modifier.fillMaxWidth().padding(WhelkSpacing.gutter),
                verticalArrangement = Arrangement.Center,
                horizontalAlignment = Alignment.CenterHorizontally,
            ) {
                Text(
                    text =
                        stringResource(
                            if (catalogFailed) {
                                R.string.plugin_store_load_failed
                            } else {
                                R.string.plugin_store_none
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

        detail?.let { plugin ->
            PluginDetailDialog(
                plugin = plugin,
                busy = plugin.id in busy,
                onInstall = { onInstall(plugin.id) },
                onUninstall = { onUninstall(plugin.id) },
                onDismiss = { detail = null },
            )
        }

        LazyColumn(
            Modifier.weight(1f),
            contentPadding =
                PaddingValues(horizontal = WhelkSpacing.large, vertical = WhelkSpacing.medium),
            verticalArrangement = Arrangement.spacedBy(WhelkSpacing.medium),
        ) {
            if (error != null) {
                item {
                    Column(
                        Modifier.clickable(onClick = onDismissError, role = Role.Button),
                        verticalArrangement = Arrangement.spacedBy(2.dp),
                    ) {
                        Warning(error)
                        Text(
                            text = stringResource(R.string.dismiss),
                            style = WhelkTheme.type.ui(13),
                            color = WhelkTheme.colors.accent,
                        )
                    }
                }
            }
            item { LedgerLabel(stringResource(R.string.plugin_store_title)) }
            items(plugins, key = { it.id }) { plugin ->
                PluginRow(
                    plugin = plugin,
                    onDetail = { detail = plugin },
                )
            }
            item {
                Text(
                    text = stringResource(R.string.plugin_store_footer),
                    style = WhelkTheme.type.ui(13),
                    color = WhelkTheme.colors.foreground,
                )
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
private fun PluginRow(
    plugin: PluginRow,
    onDetail: () -> Unit,
) {
    Row(
        Modifier.fillMaxWidth().testTag("plugin-row-${plugin.id}"),
        horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.medium),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            Text(
                text = plugin.name,
                style = WhelkTheme.type.ui(15),
                color = WhelkTheme.colors.foreground,
            )
            if (plugin.summary.isNotEmpty()) {
                Text(
                    text = plugin.summary,
                    style = WhelkTheme.type.ui(12),
                    color = WhelkTheme.colors.secondary,
                )
            }
            PluginBoundaryBadge(plugin.boundary)
        }
        if (plugin.installed) {
            Text(
                text = stringResource(R.string.plugin_installed),
                style = WhelkTheme.type.ui(12),
                color = WhelkTheme.colors.secondary,
                modifier = Modifier.testTag("plugin-installed-${plugin.id}"),
            )
        }
        TextLink(
            text = stringResource(R.string.connector_details),
            onClick = onDetail,
            modifier = Modifier.testTag("plugin-details-${plugin.id}"),
            size = 13,
        )
    }
}

@Composable
private fun PluginDetailDialog(
    plugin: PluginRow,
    busy: Boolean,
    onInstall: () -> Unit,
    onUninstall: () -> Unit,
    onDismiss: () -> Unit,
) {
    Dialog(onDismissRequest = onDismiss) {
        Column(
            Modifier
                .background(WhelkTheme.colors.surface)
                .border(WhelkSpacing.hairline, WhelkTheme.colors.hairline, RectangleShape)
                .padding(WhelkSpacing.large)
                .testTag("plugin-detail-${plugin.id}"),
            verticalArrangement = Arrangement.spacedBy(WhelkSpacing.medium),
        ) {
            Text(
                text = plugin.name,
                style = WhelkTheme.type.ui(17),
                color = WhelkTheme.colors.foreground,
            )
            PluginBoundaryBadge(plugin.boundary)
            if (plugin.description.isNotEmpty()) {
                Text(
                    text = plugin.description,
                    style = WhelkTheme.type.ui(13),
                    color = WhelkTheme.colors.foreground,
                )
            }
            if (plugin.publisher.isNotEmpty()) {
                DetailLine(
                    label = stringResource(R.string.plugin_publisher),
                    value = plugin.publisher,
                )
            }
            Row(
                horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.small),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(
                    text = stringResource(R.string.plugin_trust),
                    style = WhelkTheme.type.ui(12),
                    color = WhelkTheme.colors.secondary,
                )
                SealPill(pluginTierLabel(plugin.tier))
            }
            Text(
                text = pluginLicenseSentence(plugin.license, plugin.paid),
                style = WhelkTheme.type.ui(13),
                color = WhelkTheme.colors.foreground,
            )
            PluginReach(plugin)
            if (plugin.installed) {
                OutlineButton(
                    label = stringResource(R.string.plugin_remove),
                    onClick = onUninstall,
                    enabled = !busy,
                    destructive = true,
                    modifier = Modifier.testTag("plugin-remove-${plugin.id}"),
                )
            } else {
                AccentButton(
                    label = stringResource(R.string.plugin_install),
                    onClick = onInstall,
                    enabled = !busy,
                    modifier = Modifier.testTag("plugin-install-${plugin.id}"),
                )
            }
            OutlineButton(label = stringResource(R.string.done), onClick = onDismiss)
        }
    }
}

@Composable
private fun PluginReach(plugin: PluginRow) {
    val reaches = plugin.reaches
    if (reaches.isNullOrEmpty()) {
        Text(
            text = stringResource(R.string.plugin_reaches_nothing),
            style = WhelkTheme.type.ui(12),
            color = WhelkTheme.colors.foreground,
        )
        return
    }
    Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
        Text(
            text = stringResource(R.string.plugin_reaches),
            style = WhelkTheme.type.ui(12),
            color = WhelkTheme.colors.secondary,
        )
        reaches.forEach { host ->
            Text(
                text = host,
                style = WhelkTheme.type.data(13),
                color = WhelkTheme.colors.foreground,
                modifier = Modifier.testTag("plugin-reach-${plugin.id}"),
            )
        }
    }
}

@Composable
private fun DetailLine(
    label: String,
    value: String,
) {
    Row(horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.small)) {
        Text(
            text = label,
            style = WhelkTheme.type.ui(12),
            color = WhelkTheme.colors.secondary,
        )
        Text(
            text = value,
            style = WhelkTheme.type.ui(13),
            color = WhelkTheme.colors.foreground,
        )
    }
}

@Composable
private fun pluginTierLabel(tier: String): String =
    when (tier) {
        "unsigned" -> stringResource(R.string.connector_tier_unsigned)
        "community" -> stringResource(R.string.connector_tier_community)
        "verified" -> stringResource(R.string.connector_tier_verified)
        else -> stringResource(R.string.connector_unverified)
    }

@Composable
private fun pluginLicenseSentence(
    license: String,
    paid: Boolean,
): String =
    when {
        paid -> stringResource(R.string.plugin_license_enterprise)
        license == "apache" -> stringResource(R.string.plugin_license_apache)
        license == "bsl" -> stringResource(R.string.plugin_license_bsl)
        license == "enterprise" -> stringResource(R.string.plugin_license_enterprise)
        else -> stringResource(R.string.plugin_license_unknown, license)
    }
