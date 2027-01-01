package app.whelk.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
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
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import app.whelk.R
import app.whelk.core.adapter.Dialect
import app.whelk.core.storage.ServerConfig
import app.whelk.core.storage.ServerKind
import app.whelk.ui.components.AccentButton
import app.whelk.ui.components.HairlineDivider
import app.whelk.ui.components.LedgerLabel
import app.whelk.ui.components.LedgerRow
import app.whelk.ui.components.LedgerTextField
import app.whelk.ui.components.LocalServers
import app.whelk.ui.components.ManagedNotice
import app.whelk.ui.components.ModelSelector
import app.whelk.ui.components.ServerExposureNotice
import app.whelk.ui.components.StatusDot
import app.whelk.ui.components.TextLink
import app.whelk.ui.theme.WhelkSpacing
import app.whelk.ui.theme.WhelkTheme
import uniffi.whelk_core.WorkspacePathProblem
import uniffi.whelk_core.workspacePath
import java.util.UUID

sealed interface ConnectionTest {
    data object Idle : ConnectionTest

    data object Running : ConnectionTest

    data class Reachable(
        val models: List<String>,
    ) : ConnectionTest

    data class Failed(
        val message: String,
    ) : ConnectionTest
}

private const val DAEMON_PORT = 41235
private const val OPENCODE_PORT = 4096

/**
 * OpenCode is a Work backend, not a chat adapter, so its address is saved
 * without a chat connection test. Every other kind this form adds offers one.
 */
internal fun kindOffersConnectionTest(kind: ServerKind): Boolean = kind != ServerKind.OPENCODE

@Composable
fun AddServerScreen(
    test: ConnectionTest,
    onTest: (ServerConfig, String?) -> Unit,
    onSave: (ServerConfig, String?) -> Unit,
    onBack: () -> Unit,
    modifier: Modifier = Modifier,
    preset: Dialect? = null,
    // A row being edited: every field starts from it, and Save keeps its id,
    // its key (unless a new one is typed) and the models it has read.
    existing: ServerConfig? = null,
    // The guided flow opens this form on a chosen kind, or on a discovered
    // address it tests at once.
    initialKind: ServerKind? = null,
    initialDialect: Dialect? = null,
    initialAddress: String? = null,
    autoTest: Boolean = false,
    cloudNotice: String? = null,
) {
    var name by remember { mutableStateOf(existing?.name.orEmpty()) }
    var host by remember {
        mutableStateOf(
            existing?.baseUrl
                ?: initialAddress
                ?: if (initialKind == ServerKind.ANTHROPIC) "https://api.anthropic.com" else "",
        )
    }
    var apiKey by remember { mutableStateOf("") }
    var dialect by remember {
        mutableStateOf(
            existing?.takeIf { it.kind == ServerKind.OPENAI_COMPAT }?.dialect
                ?: initialDialect ?: preset ?: Dialect.LM_STUDIO,
        )
    }
    var cloud by remember {
        mutableStateOf(existing?.kind == ServerKind.ANTHROPIC || initialKind == ServerKind.ANTHROPIC)
    }
    var openRouter by remember { mutableStateOf(false) }
    var work by remember {
        mutableStateOf(
            existing?.kind == ServerKind.WHELK_DAEMON ||
                initialKind == ServerKind.WHELK_DAEMON ||
                (existing == null && initialKind == null && preset == null),
        )
    }
    var agent by remember {
        mutableStateOf(existing?.kind == ServerKind.OPENCODE || initialKind == ServerKind.OPENCODE)
    }
    var workspace by remember { mutableStateOf(existing?.workspace.orEmpty()) }
    var workspaceRefusal by remember { mutableStateOf<String?>(null) }

    var defaultModel by remember { mutableStateOf(existing?.defaultModel) }

    LaunchedEffect(test) {
        val found = (test as? ConnectionTest.Reachable)?.models.orEmpty()
        if (found.isEmpty()) return@LaunchedEffect
        if (defaultModel !in found) defaultModel = found.first()
    }

    fun draft() =
        ServerConfig(
            id = existing?.id ?: UUID.randomUUID().toString(),
            hasApiKey = existing?.hasApiKey ?: false,
            cachedModels = existing?.cachedModels.orEmpty(),
            sharedFrom = existing?.sharedFrom,
            createdAt = existing?.createdAt ?: System.currentTimeMillis(),
            name =
                name.ifBlank {
                    when {
                        work -> ServerKind.WHELK_DAEMON.displayName
                        cloud -> ServerKind.ANTHROPIC.displayName
                        openRouter -> "OpenRouter"
                        agent -> ServerKind.OPENCODE.displayName
                        else -> dialect.displayName
                    }
                },
            baseUrl = host.trim(),
            kind =
                when {
                    work -> ServerKind.WHELK_DAEMON
                    cloud -> ServerKind.ANTHROPIC
                    agent -> ServerKind.OPENCODE
                    else -> ServerKind.OPENAI_COMPAT
                },
            // A Whelk Server or an agent backend speaks one wire; a provider
            // dialect on its row is a wrong persisted value even when nothing
            // reads it.
            dialect = if (work || agent) Dialect.GENERIC else dialect,
            defaultModel = defaultModel,
            workspace = if (work || agent) workspace.trim().ifEmpty { null } else null,
        )

    LaunchedEffect(Unit) {
        if (autoTest && host.isNotBlank()) onTest(draft(), apiKey.takeIf { it.isNotBlank() })
    }

    Column(
        modifier
            .fillMaxSize()
            .background(WhelkTheme.colors.background)
            .windowInsetsPadding(WindowInsets.safeDrawing)
            .verticalScroll(rememberScrollState()),
    ) {
        Row(
            Modifier
                .fillMaxWidth()
                .padding(horizontal = WhelkSpacing.large, vertical = WhelkSpacing.medium),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.medium),
        ) {
            TextLink(text = stringResource(R.string.back), onClick = onBack)
            Text(
                text = if (existing == null) "Add a server" else "Edit server",
                style = WhelkTheme.type.ui(17),
                color = WhelkTheme.colors.foreground,
            )
        }
        HairlineDivider()

        LedgerLabel(stringResource(R.string.add_server_kind_label), Modifier.padding(WhelkSpacing.large))
        HairlineDivider()
        LedgerRow(
            selected = work,
            onClick = {
                work = true
                cloud = false
                openRouter = false
                agent = false
            },
        ) {
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.small),
            ) {
                Text(
                    text = stringResource(R.string.add_server_whelk),
                    style = WhelkTheme.type.ui(17),
                    color = WhelkTheme.colors.foreground,
                )
                Text(
                    text = stringResource(R.string.add_server_whelk_detail),
                    style = WhelkTheme.type.label(10),
                    color = WhelkTheme.colors.secondary,
                )
            }
        }
        HairlineDivider()
        Dialect.entries.forEach { option ->
            LedgerRow(
                selected = option == dialect && !cloud && !openRouter && !work && !agent,
                onClick = {
                    dialect = option
                    cloud = false
                    openRouter = false
                    work = false
                    agent = false
                },
            ) {
                Text(
                    text = option.displayName,
                    style = WhelkTheme.type.ui(17),
                    color = WhelkTheme.colors.foreground,
                )
            }
            HairlineDivider()
        }

        LedgerRow(
            selected = cloud,
            onClick =
                if (cloudNotice == null) {
                    {
                        cloud = true
                        work = false
                        openRouter = false
                        agent = false
                        host = "https://api.anthropic.com"
                    }
                } else {
                    null
                },
        ) {
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.small),
            ) {
                Text(
                    // lint-copy: not-user-facing a provider name
                    text = "Anthropic",
                    style = WhelkTheme.type.ui(17),
                    color = WhelkTheme.colors.foreground,
                )
                Text(
                    text = stringResource(R.string.arm_model_leaves_device),
                    style = WhelkTheme.type.label(10),
                    color = WhelkTheme.colors.secondary,
                )
            }
        }
        cloudNotice?.let { ManagedNotice(it, tag = "add-server-cloud-managed") }
        HairlineDivider()
        LedgerRow(
            selected = openRouter,
            onClick =
                if (cloudNotice == null) {
                    {
                        openRouter = true
                        cloud = false
                        work = false
                        agent = false
                        dialect = Dialect.GENERIC
                        host = "https://openrouter.ai/api/v1"
                    }
                } else {
                    null
                },
        ) {
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.small),
            ) {
                Text(
                    // lint-copy: not-user-facing a provider name
                    text = "OpenRouter",
                    style = WhelkTheme.type.ui(17),
                    color = WhelkTheme.colors.foreground,
                )
                Text(
                    text = stringResource(R.string.arm_model_leaves_device),
                    style = WhelkTheme.type.label(10),
                    color = WhelkTheme.colors.secondary,
                )
            }
        }
        HairlineDivider()
        LedgerRow(selected = agent, onClick = {
            agent = true
            work = false
            cloud = false
            openRouter = false
        }) {
            Text(
                text = stringResource(R.string.add_flow_kind_opencode),
                style = WhelkTheme.type.ui(17),
                color = WhelkTheme.colors.foreground,
            )
        }
        HairlineDivider()

        if (work || agent) {
            Column(
                Modifier.padding(WhelkSpacing.large),
                verticalArrangement = Arrangement.spacedBy(WhelkSpacing.small),
            ) {
                LedgerTextField(
                    value = workspace,
                    onValueChange = { workspace = it },
                    // lint-copy: not-user-facing an example path
                    placeholder = "/home/you/project",
                    label = stringResource(R.string.setup_hub_workspace),
                    mono = true,
                    keyboardType = KeyboardType.Uri,
                )
                if (work) {
                    Text(
                        text =
                            "The directory the agent may read and write, as an absolute path on the " +
                                "server. Without it, conversations on this server open as plain chats.",
                        style = WhelkTheme.type.ui(13),
                        color = WhelkTheme.colors.foreground,
                    )
                }
            }
            HairlineDivider()
        }

        Column(
            Modifier.padding(WhelkSpacing.large),
            verticalArrangement = Arrangement.spacedBy(WhelkSpacing.medium),
        ) {
            LedgerLabel(stringResource(R.string.add_server_address_label))
            LedgerTextField(
                value = host,
                onValueChange = { host = it },
                placeholder =
                    "http://mac-studio.local:${
                        when {
                            agent -> OPENCODE_PORT
                            work -> DAEMON_PORT
                            else -> dialect.defaultPort ?: 1234
                        }
                    }",
                mono = true,
                keyboardType = KeyboardType.Uri,
            )
            ServerExposureNotice(host)

            if (!work && !agent && !openRouter) {
                LocalServers(host) { found, kind ->
                    host = found
                    Dialect.fromWire(kind).let { dialect = it }
                }
            }

            LedgerLabel(stringResource(R.string.add_server_name_label))
            LedgerTextField(
                value = name,
                onValueChange = { name = it },
                placeholder = if (agent) ServerKind.OPENCODE.displayName else dialect.displayName,
            )

            if (!agent) {
                LedgerLabel(if (work) "API key" else "API key, if it needs one")
                LedgerTextField(
                    value = apiKey,
                    onValueChange = { apiKey = it },
                    placeholder =
                        when {
                            existing?.hasApiKey == true -> "Kept. Type to replace it."
                            work -> "The server's token"
                            else -> "Optional"
                        },
                    mono = true,
                    visualTransformation = PasswordVisualTransformation(),
                )
                if (work) {
                    Text(
                        text =
                            "The token the server was started with, its WHELK_SERVER_TOKEN. " +
                                "The server refuses every request without it.",
                        style = WhelkTheme.type.ui(13),
                        color = WhelkTheme.colors.foreground,
                    )
                }
            }

            if (agent) {
                Text(
                    text = stringResource(R.string.add_flow_opencode_note),
                    style = WhelkTheme.type.ui(13),
                    color = WhelkTheme.colors.foreground,
                )
            }

            when (test) {
                is ConnectionTest.Idle -> Unit
                is ConnectionTest.Running ->
                    Text(
                        text = stringResource(R.string.add_server_checking),
                        style = WhelkTheme.type.ui(15),
                        color = WhelkTheme.colors.secondary,
                    )

                is ConnectionTest.Reachable ->
                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.small),
                    ) {
                        StatusDot(WhelkTheme.colors.success)
                        Text(
                            text = stringResource(R.string.add_server_reachable, test.models.size),
                            style = WhelkTheme.type.ui(15),
                            color = WhelkTheme.colors.foreground,
                        )
                    }

                is ConnectionTest.Failed ->
                    Row(
                        verticalAlignment = Alignment.Top,
                        horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.small),
                    ) {
                        StatusDot(WhelkTheme.colors.failure)
                        Text(
                            text = test.message,
                            style = WhelkTheme.type.ui(15),
                            color = WhelkTheme.colors.foreground,
                        )
                    }
            }

            val found =
                (test as? ConnectionTest.Reachable)?.models
                    ?: existing?.cachedModels?.map { it.id }.orEmpty()
            if (found.isNotEmpty()) {
                HairlineDivider()
                LedgerLabel(stringResource(R.string.add_server_default_model_label))
                Text(
                    text = stringResource(R.string.add_server_default_model_hint),
                    style = WhelkTheme.type.ui(13),
                    color = WhelkTheme.colors.foreground,
                )
                ModelSelector(
                    models = found,
                    selected = defaultModel,
                    onSelect = { defaultModel = it },
                )
            }

            workspaceRefusal?.let { message ->
                Text(
                    text = message,
                    style = WhelkTheme.type.ui(15),
                    color = WhelkTheme.colors.failure,
                )
            }
            Row(horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.small)) {
                if (!agent) {
                    app.whelk.ui.components.OutlineButton(
                        label = stringResource(R.string.add_server_test),
                        onClick = { onTest(draft(), apiKey.takeIf { it.isNotBlank() }) },
                        enabled = host.isNotBlank(),
                    )
                }
                val relativeText = stringResource(R.string.workspace_relative)
                AccentButton(
                    label = stringResource(R.string.save),
                    onClick = {
                        try {
                            workspacePath(workspace)
                            workspaceRefusal = null
                            onSave(draft(), apiKey.takeIf { it.isNotBlank() })
                        } catch (problem: WorkspacePathProblem) {
                            workspaceRefusal = relativeText
                        }
                    },
                    enabled = host.isNotBlank(),
                )
            }
        }
    }
}
