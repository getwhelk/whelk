package app.whelk.ui.chat

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Switch
import androidx.compose.material3.SwitchDefaults
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.disabled
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.KeyboardType
import app.whelk.R
import app.whelk.core.adapter.WhelkHubAdapter
import app.whelk.core.storage.ServerConfig
import app.whelk.core.storage.ServerKind
import app.whelk.ui.components.HairlineDivider
import app.whelk.ui.components.LedgerLabel
import app.whelk.ui.components.LedgerRow
import app.whelk.ui.components.LedgerTextField
import app.whelk.ui.components.ManagedNotice
import app.whelk.ui.components.ModelSelector
import app.whelk.ui.components.OutlineButton
import app.whelk.ui.theme.WhelkSpacing
import app.whelk.ui.theme.WhelkTheme
import uniffi.whelk_core.ApprovalRung
import uniffi.whelk_core.ArmExposure
import uniffi.whelk_core.HubGitSource
import uniffi.whelk_core.RouterTask
import uniffi.whelk_core.TeamPolicy
import uniffi.whelk_core.approvalRungWire
import uniffi.whelk_core.policyAllowsRung
import uniffi.whelk_core.policyCapsRung
import uniffi.whelk_core.serverRouteModel
import uniffi.whelk_core.spendLabel
import uniffi.whelk_core.workspacePath

@Composable
fun ArmSheet(
    backends: List<ServerConfig>,
    onArm: (
        server: ServerConfig,
        workspace: String,
        model: String,
        mcpServers: List<String>,
        policy: ApprovalRung?,
        git: HubGitSource?,
    ) -> Unit,
    onCancel: () -> Unit,
    onAddServer: () -> Unit = {},
    onExposure: suspend (ServerConfig) -> ArmExposure?,
    onMcpServers: suspend (ServerConfig) -> Result<List<WhelkHubAdapter.NamedMcpServer>>,
    onWorkspaces: suspend (ServerConfig) -> Result<List<WhelkHubAdapter.KnownWorkspace>>,
    startingRung: ApprovalRung,
    modifier: Modifier = Modifier,
    teamPolicy: TeamPolicy? = null,
    managedPolicy: TeamPolicy? = null,
) {
    var backend by remember { mutableStateOf(backends.firstOrNull()) }
    var workspace by remember { mutableStateOf("") }
    var exposure by remember { mutableStateOf("") }
    var model by remember { mutableStateOf("") }
    var mcpServers by remember { mutableStateOf(emptyList<WhelkHubAdapter.NamedMcpServer>()) }
    var mcpPicked by remember { mutableStateOf(emptySet<String>()) }
    var mcpUnread by remember { mutableStateOf(false) }
    var knownWorkspaces by remember { mutableStateOf(emptyList<WhelkHubAdapter.KnownWorkspace>()) }
    var cloneRemote by remember { mutableStateOf("") }
    var cloneBase by remember { mutableStateOf("") }
    var cloneBranch by remember { mutableStateOf("") }
    var rung by remember { mutableStateOf(startingRung) }
    LaunchedEffect(backend?.id) {
        mcpServers = emptyList()
        mcpPicked = emptySet()
        mcpUnread = false
        val chosen = backend ?: return@LaunchedEffect
        onMcpServers(chosen)
            .onSuccess { mcpServers = it }
            .onFailure { mcpUnread = true }
    }
    LaunchedEffect(backend?.id) {
        knownWorkspaces = emptyList()
        val chosen = backend ?: return@LaunchedEffect
        onWorkspaces(chosen).onSuccess { listed ->
            knownWorkspaces = listed
            if (workspace.isBlank()) {
                listed.firstOrNull()?.let { workspace = it.path }
            }
        }
    }
    val paidOneCapped = stringResource(R.string.arm_exposure_capped)
    val paidOneUncapped = stringResource(R.string.arm_exposure_uncapped)
    LaunchedEffect(backend?.id) {
        exposure = ""
        model = backend?.defaultModel ?: backend?.cachedModels?.firstOrNull()?.id ?: ""
        val chosen = backend ?: return@LaunchedEffect
        val answer = onExposure(chosen) ?: return@LaunchedEffect
        if (answer.paidConnectors == 0u) return@LaunchedEffect
        exposure =
            if (answer.cappedToNothing) {
                paidOneCapped.format(answer.paidConnectors.toInt())
            } else {
                paidOneUncapped.format(
                    answer.paidConnectors.toInt(),
                    spendLabel(answer.worstCallMicros),
                )
            }
    }

    Column(
        modifier
            .fillMaxWidth()
            .background(WhelkTheme.colors.background)
            .verticalScroll(rememberScrollState())
            .padding(bottom = WhelkSpacing.large),
    ) {
        Column(Modifier.padding(WhelkSpacing.large)) {
            Text(
                text = stringResource(R.string.arm_title),
                style = WhelkTheme.type.ui(17),
                color = WhelkTheme.colors.foreground,
            )
            Text(
                text =
                    "The agent runs commands and edits files in the workspace you name, " +
                        "on the machine you point it at. It asks before anything that matters, " +
                        "and every answer is kept in this transcript.",
                style = WhelkTheme.type.ui(15),
                color = WhelkTheme.colors.secondary,
                modifier = Modifier.padding(top = WhelkSpacing.small),
            )
        }
        HairlineDivider()

        if (backends.isEmpty()) {
            Column(Modifier.padding(WhelkSpacing.large)) {
                Text(
                    text = stringResource(R.string.arm_no_backend),
                    style = WhelkTheme.type.ui(17),
                    color = WhelkTheme.colors.foreground,
                )
                Text(
                    text = stringResource(R.string.arm_no_backend_detail),
                    style = WhelkTheme.type.ui(15),
                    color = WhelkTheme.colors.foreground,
                    modifier = Modifier.padding(top = WhelkSpacing.tight),
                )
            }
            Row(
                Modifier.padding(horizontal = WhelkSpacing.large),
                horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.small),
            ) {
                OutlineButton(label = stringResource(R.string.add_whelk_server), onClick = onAddServer)
                OutlineButton(label = stringResource(R.string.close), onClick = onCancel)
            }
            return@Column
        }

        LedgerLabel(stringResource(R.string.add_server_whelk), Modifier.padding(WhelkSpacing.large))
        HairlineDivider()
        backends.forEach { server ->
            LedgerRow(selected = server.id == backend?.id, onClick = { backend = server }) {
                Column {
                    Text(
                        text = server.name,
                        style = WhelkTheme.type.ui(17),
                        color = WhelkTheme.colors.foreground,
                    )
                    Text(
                        text = server.baseUrl,
                        style = WhelkTheme.type.data(12),
                        color = WhelkTheme.colors.secondary,
                    )
                }
            }
            HairlineDivider()
        }

        Column(
            Modifier.padding(WhelkSpacing.large),
            verticalArrangement = Arrangement.spacedBy(WhelkSpacing.medium),
        ) {
            LedgerLabel(stringResource(R.string.arm_workspace_label))
            if (knownWorkspaces.isNotEmpty()) {
                WorkspacePicker(
                    options = knownWorkspaces,
                    selected = workspace,
                    onSelect = { workspace = it },
                )
            }
            LedgerTextField(
                value = workspace,
                onValueChange = { workspace = it },
                // lint-copy: not-user-facing an example path
                placeholder = "~/Projects/whelk",
                mono = true,
                keyboardType = KeyboardType.Uri,
            )
            Text(
                text = stringResource(R.string.arm_workspace_hint),
                style = WhelkTheme.type.ui(13),
                color = WhelkTheme.colors.foreground,
            )
            if (workspace.isNotBlank() && runCatching { workspacePath(workspace) }.isFailure) {
                Text(
                    text = stringResource(R.string.workspace_relative),
                    style = WhelkTheme.type.ui(13),
                    color = WhelkTheme.colors.failure,
                )
            }
            LedgerLabel(stringResource(R.string.arm_clone_label))
            LedgerTextField(
                value = cloneRemote,
                onValueChange = { cloneRemote = it },
                // lint-copy: not-user-facing an example remote
                placeholder = "owner/repo or a git URL",
                mono = true,
                keyboardType = KeyboardType.Uri,
            )
            if (cloneRemote.isNotBlank()) {
                LedgerTextField(
                    value = cloneBase,
                    onValueChange = { cloneBase = it },
                    // lint-copy: not-user-facing an example branch
                    placeholder = "main",
                    mono = true,
                )
                LedgerTextField(
                    value = cloneBranch,
                    onValueChange = { cloneBranch = it },
                    // lint-copy: not-user-facing an example branch
                    placeholder = "whelk/work",
                    mono = true,
                )
            }
            if (exposure.isNotEmpty()) {
                Text(
                    text = exposure,
                    style = WhelkTheme.type.ui(13),
                    color = WhelkTheme.colors.foreground,
                    modifier = Modifier.testTag("arm-exposure"),
                )
            }
        }

        if (backend?.kind == ServerKind.WHELK_DAEMON) {
            ApprovalRungPicker(
                picked = rung,
                onPick = { rung = it },
                teamPolicy = teamPolicy,
                managedBy = managedPolicy?.takeIf { it.autonomyCeiling != null }?.setBy,
            )
            HairlineDivider()
        }

        if (mcpServers.isNotEmpty() || mcpUnread) {
            McpServerPicker(
                servers = mcpServers,
                picked = mcpPicked,
                unread = mcpUnread,
                onToggle = { name, on -> mcpPicked = if (on) mcpPicked + name else mcpPicked - name },
            )
        }

        Column(
            Modifier.padding(WhelkSpacing.large),
            verticalArrangement = Arrangement.spacedBy(WhelkSpacing.medium),
        ) {
            LedgerLabel(stringResource(R.string.arm_model_label))
            Text(
                text = stringResource(R.string.arm_model_optional_hint),
                style = WhelkTheme.type.ui(13),
                color = WhelkTheme.colors.foreground,
            )
            ModelSelector(
                models = backend?.cachedModels.orEmpty().map { it.id },
                selected = model,
                onSelect = { model = it },
            )
            LedgerTextField(
                value = model,
                onValueChange = { model = it },
                // lint-copy: not-user-facing an example model id
                placeholder = "qwen3-coder-30b",
                mono = true,
            )

            val typedWorkspace =
                if (workspace.isBlank()) {
                    ""
                } else {
                    runCatching { workspacePath(workspace) }.getOrNull().orEmpty()
                }
            val workspaceUsable = workspace.isBlank() || typedWorkspace.isNotEmpty()

            Row(horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.small)) {
                OutlineButton(label = stringResource(R.string.cancel), onClick = onCancel)
                OutlineButton(
                    label = stringResource(R.string.arm_confirm),
                    enabled = backend != null && workspaceUsable,
                    onClick = {
                        val server = backend ?: return@OutlineButton
                        val resolved =
                            model.trim().ifBlank {
                                server.defaultModel
                                    ?: server.cachedModels.firstOrNull()?.id
                                    ?: serverRouteModel(RouterTask.CODE)
                            }
                        val git = cloneSource(cloneRemote, cloneBase, cloneBranch)
                        onArm(
                            server,
                            if (git != null) "" else typedWorkspace,
                            resolved,
                            WhelkHubAdapter.pickedMcpServers(mcpServers, mcpPicked),
                            rungFor(server.kind, rung, teamPolicy),
                            git,
                        )
                    },
                )
            }
        }
    }
}

internal fun rungFor(
    kind: ServerKind,
    rung: ApprovalRung,
    teamPolicy: TeamPolicy?,
): ApprovalRung? =
    rung
        .takeIf { kind == ServerKind.WHELK_DAEMON }
        ?.let { picked -> teamPolicy?.let { policyCapsRung(it, picked) } ?: picked }

private fun cloneSource(
    remote: String,
    base: String,
    branch: String,
): HubGitSource? {
    val raw = remote.trim()
    if (raw.isEmpty()) return null
    val full =
        when {
            raw.contains("://") || raw.contains("@") -> raw
            raw.split("/").size == 2 -> "https://github.com/$raw.git"
            else -> raw
        }
    return HubGitSource(
        remote = full,
        base = base.trim().ifBlank { "main" },
        branch = branch.trim().ifBlank { "whelk/work" },
    )
}

@Composable
private fun rungTitle(rung: ApprovalRung): String =
    stringResource(
        when (rung) {
            ApprovalRung.EVERY_ACTION -> R.string.arm_rung_every_action
            ApprovalRung.WRITES -> R.string.arm_rung_writes
            ApprovalRung.LEAVES_WORKSPACE -> R.string.arm_rung_leaves_workspace
            ApprovalRung.NETWORK_ONLY -> R.string.arm_rung_network_only
        },
    )

@Composable
private fun rungMeaning(rung: ApprovalRung): String =
    stringResource(
        when (rung) {
            ApprovalRung.EVERY_ACTION -> R.string.arm_rung_every_action_meaning
            ApprovalRung.WRITES -> R.string.arm_rung_writes_meaning
            ApprovalRung.LEAVES_WORKSPACE -> R.string.arm_rung_leaves_workspace_meaning
            ApprovalRung.NETWORK_ONLY -> R.string.arm_rung_network_only_meaning
        },
    )

@Composable
private fun ApprovalRungPicker(
    picked: ApprovalRung,
    onPick: (ApprovalRung) -> Unit,
    teamPolicy: TeamPolicy?,
    managedBy: String?,
) {
    LedgerLabel(stringResource(R.string.arm_approval_label), Modifier.padding(WhelkSpacing.large))
    HairlineDivider()
    Text(
        text = stringResource(R.string.arm_tools_granted),
        style = WhelkTheme.type.ui(13),
        color = WhelkTheme.colors.foreground,
        modifier = Modifier.padding(WhelkSpacing.large),
    )
    if (managedBy != null) {
        ManagedNotice(stringResource(R.string.policy_managed_autonomy, managedBy), tag = "arm-approval-managed")
    }
    ApprovalRung.entries.forEach { rung ->
        val allowed = teamPolicy?.let { policyAllowsRung(it, rung) } ?: true
        LedgerRow(
            selected = rung == picked,
            onClick = if (allowed) ({ onPick(rung) }) else null,
            modifier =
                Modifier
                    .testTag("arm-approval-${approvalRungWire(rung)}")
                    .then(if (allowed) Modifier else Modifier.semantics { disabled() }),
        ) {
            Text(
                text = rungTitle(rung),
                style = WhelkTheme.type.ui(17),
                color = if (allowed) WhelkTheme.colors.foreground else WhelkTheme.colors.secondary,
            )
        }
        HairlineDivider()
    }
    Text(
        text = rungMeaning(picked),
        style = WhelkTheme.type.ui(13),
        color = WhelkTheme.colors.foreground,
        modifier = Modifier.padding(WhelkSpacing.large),
    )
}

@Composable
private fun WorkspacePicker(
    options: List<WhelkHubAdapter.KnownWorkspace>,
    selected: String,
    onSelect: (String) -> Unit,
) {
    options.forEach { option ->
        LedgerRow(
            selected = option.path == selected,
            onClick = { onSelect(option.path) },
            modifier = Modifier.testTag("arm-workspace-option-${option.path}"),
        ) {
            Column {
                Text(
                    text = option.path,
                    style = WhelkTheme.type.data(14),
                    color = WhelkTheme.colors.foreground,
                )
                Text(
                    text = workspaceSourceLabel(option.source),
                    style = WhelkTheme.type.ui(13),
                    color = WhelkTheme.colors.secondary,
                )
            }
        }
    }
}

@Composable
private fun workspaceSourceLabel(source: String): String =
    stringResource(
        if (source == "configured") {
            R.string.arm_workspace_source_configured
        } else {
            R.string.arm_workspace_source_recent
        },
    )

@Composable
private fun McpServerPicker(
    servers: List<WhelkHubAdapter.NamedMcpServer>,
    picked: Set<String>,
    unread: Boolean,
    onToggle: (String, Boolean) -> Unit,
) {
    Column(
        Modifier.padding(WhelkSpacing.large),
        verticalArrangement = Arrangement.spacedBy(WhelkSpacing.medium),
    ) {
        LedgerLabel(stringResource(R.string.arm_mcp_servers_label))
        Text(
            text = stringResource(R.string.arm_mcp_servers_hint),
            style = WhelkTheme.type.ui(13),
            color = WhelkTheme.colors.foreground,
        )
        if (unread) {
            Text(
                text = stringResource(R.string.arm_mcp_servers_unread),
                style = WhelkTheme.type.ui(13),
                color = WhelkTheme.colors.foreground,
            )
        }
        servers.forEach { server ->
            Row(
                verticalAlignment = Alignment.CenterVertically,
                modifier = Modifier.fillMaxWidth().testTag("arm-mcp-server-${server.name}"),
            ) {
                Column(Modifier.weight(1f)) {
                    Text(
                        text = server.name,
                        style = WhelkTheme.type.data(14),
                        color = WhelkTheme.colors.foreground,
                    )
                    server.problem?.let {
                        Text(
                            text = it,
                            style = WhelkTheme.type.ui(13),
                            color = WhelkTheme.colors.foreground,
                        )
                    }
                }
                Switch(
                    checked = server.name in picked,
                    enabled = server.healthy,
                    onCheckedChange = { onToggle(server.name, it) },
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
}
