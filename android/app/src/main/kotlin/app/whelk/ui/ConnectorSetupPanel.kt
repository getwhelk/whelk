package app.whelk.ui

import android.content.Context
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Switch
import androidx.compose.material3.SwitchDefaults
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.unit.dp
import app.whelk.R
import app.whelk.core.adapter.WhelkHubAdapter
import app.whelk.core.storage.SecretStore
import app.whelk.hubBearer
import app.whelk.models.BrainEpisode
import app.whelk.models.ConnectorSetup
import app.whelk.models.McpServerRow
import app.whelk.models.MemoryEntry
import app.whelk.models.ServerModels
import app.whelk.models.SetupAccess
import app.whelk.models.SetupField
import app.whelk.models.StyleProfileView
import app.whelk.models.TransportFailure
import app.whelk.settings.allowedConnectors
import app.whelk.ui.components.HairlineDivider
import app.whelk.ui.components.LedgerLabel
import app.whelk.ui.components.LedgerTextField
import app.whelk.ui.components.OutlineButton
import app.whelk.ui.components.StatusDot
import app.whelk.ui.components.TextLink
import app.whelk.ui.theme.WhelkSpacing
import app.whelk.ui.theme.WhelkTheme
import app.whelk.whelk
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

const val CONNECTOR_SETUP_TAG = "connector-setup"
const val CONNECTOR_SETUP_READ_ONLY_TAG = "connector-setup-read-only"
const val MCP_SETUP_TAG = "mcp-setup"

@Composable
fun ConnectorSetupPanel(
    baseUrl: String,
    serverId: String,
    secrets: SecretStore,
    modifier: Modifier = Modifier,
    onManageAgents: (String) -> Unit = {},
) {
    val container = LocalContext.current.whelk
    val managedPolicy by container.settings.managedPolicy.collectAsState()
    var expanded by remember { mutableStateOf(false) }
    var round by remember { mutableIntStateOf(0) }
    var access by remember { mutableStateOf<SetupAccess?>(null) }
    var nodePresent by remember { mutableStateOf(true) }
    var memberCatalog by remember { mutableStateOf<List<WhelkHubAdapter.ConnectorInfo>?>(null) }
    var loadFailed by remember { mutableStateOf(false) }
    LaunchedEffect(expanded, round) {
        if (!expanded) return@LaunchedEffect
        loadFailed = false
        val resolved =
            withContext(Dispatchers.IO) {
                runCatching { ServerModels(baseUrl, secrets.apiKey(serverId)).setupAccess() }.getOrNull()
            }
        if (resolved == null) {
            loadFailed = true
            return@LaunchedEffect
        }
        access = resolved
        nodePresent = (resolved as? SetupAccess.Operator)?.setup?.nodePresent ?: true
        if (resolved is SetupAccess.Member) {
            withContext(Dispatchers.IO) {
                runCatching {
                    WhelkHubAdapter(
                        context = container.appContext,
                        baseUrl = baseUrl,
                        bearerToken = hubBearer(serverId, secrets, container.settings),
                        member = secrets.apiKey(serverId),
                    ).catalog()
                }
            }.onSuccess { memberCatalog = allowedConnectors(container.settings.policy.value, it) }
                .onFailure { loadFailed = true }
        }
    }
    Column(
        modifier
            .fillMaxWidth()
            .padding(horizontal = WhelkSpacing.large),
        verticalArrangement = Arrangement.spacedBy(WhelkSpacing.small),
    ) {
        TextLink(
            text = stringResource(if (expanded) R.string.setup_hide else R.string.setup_show),
            onClick = { expanded = !expanded },
        )
        val managedBy = managedPolicy?.takeIf { it.connectorAllowlist != null }?.setBy
        if (expanded && managedBy != null) {
            Text(
                text = stringResource(R.string.policy_managed_connectors, managedBy),
                style = WhelkTheme.type.ui(13),
                color = WhelkTheme.colors.foreground,
                modifier = Modifier.testTag("connector-setup-managed"),
            )
        }
        if (expanded && loadFailed) {
            Text(
                text = stringResource(R.string.connectors_catalog_failed),
                style = WhelkTheme.type.ui(15),
                color = WhelkTheme.colors.failure,
            )
            OutlineButton(label = stringResource(R.string.turn_retry), onClick = { round++ })
        } else if (expanded) {
            when (val current = access) {
                null ->
                    Text(
                        text = stringResource(R.string.health_checking),
                        style = WhelkTheme.type.ui(15),
                        color = WhelkTheme.colors.secondary,
                    )
                SetupAccess.Member ->
                    Column(
                        Modifier.testTag(CONNECTOR_SETUP_READ_ONLY_TAG),
                        verticalArrangement = Arrangement.spacedBy(WhelkSpacing.small),
                    ) {
                        when (val catalog = memberCatalog) {
                            null ->
                                Text(
                                    text = stringResource(R.string.health_checking),
                                    style = WhelkTheme.type.ui(15),
                                    color = WhelkTheme.colors.secondary,
                                )
                            else ->
                                if (catalog.isEmpty()) {
                                    Text(
                                        text = stringResource(R.string.setup_member_note),
                                        style = WhelkTheme.type.ui(13),
                                        color = WhelkTheme.colors.secondary,
                                    )
                                } else {
                                    LedgerLabel(stringResource(R.string.setup_connectors_title))
                                    catalog.forEach { connector ->
                                        HairlineDivider()
                                        MemberConnectorRow(connector)
                                    }
                                    HairlineDivider()
                                    Text(
                                        text = stringResource(R.string.setup_member_connectors_footer),
                                        style = WhelkTheme.type.ui(13),
                                        color = WhelkTheme.colors.secondary,
                                    )
                                }
                        }
                    }
                is SetupAccess.Operator ->
                    Column(
                        Modifier.testTag(CONNECTOR_SETUP_TAG),
                        verticalArrangement = Arrangement.spacedBy(WhelkSpacing.small),
                    ) {
                        LedgerLabel(stringResource(R.string.setup_connectors_title))
                        current.setup.connectors.forEach {
                            HairlineDivider()
                            ConnectorCard(it, nodePresent, baseUrl, serverId, secrets) { round++ }
                        }
                        HairlineDivider()
                        McpSection(current.mcp, baseUrl, serverId, secrets) { round++ }
                        HairlineDivider()
                        AgentsSection { onManageAgents(serverId) }
                        HairlineDivider()
                        BrainSection(baseUrl, serverId, secrets)
                        HairlineDivider()
                        StyleSection(baseUrl, serverId, secrets)
                    }
            }
        }
    }
}

@Composable
private fun MemberConnectorRow(connector: WhelkHubAdapter.ConnectorInfo) {
    Column(
        Modifier.testTag("member-connector-${connector.id}"),
        verticalArrangement = Arrangement.spacedBy(WhelkSpacing.tight),
    ) {
        Row(
            Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.small),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(
                text = connector.displayName,
                style = WhelkTheme.type.ui(15),
                color = WhelkTheme.colors.foreground,
                modifier = Modifier.weight(1f),
            )
            Text(
                text =
                    stringResource(
                        if (connector.enabled) R.string.connectors_mcp_on else R.string.connectors_mcp_off,
                    ),
                style = WhelkTheme.type.ui(12),
                color = WhelkTheme.colors.secondary,
            )
        }
        if (connector.badged) {
            Text(
                text = stringResource(R.string.connector_leaves_your_network),
                style = WhelkTheme.type.ui(12),
                color = WhelkTheme.colors.foreground,
            )
        }
    }
}

private fun describeFailure(
    context: Context,
    problem: Throwable,
): String =
    (problem as? TransportFailure)?.error?.userMessage(context)
        ?: context.getString(app.whelk.core.R.string.error_network_other)

@Composable
private fun StatusLine(connector: ConnectorSetup) {
    val color =
        when (connector.state) {
            "ready" -> WhelkTheme.colors.success
            "broken" -> WhelkTheme.colors.failure
            else -> WhelkTheme.colors.secondary
        }
    val label =
        stringResource(
            when (connector.state) {
                "ready" -> R.string.setup_state_ready
                "needs_setup" -> R.string.setup_state_needs_setup
                "needs_auth" -> R.string.setup_state_needs_auth
                else -> R.string.setup_state_broken
            },
        )
    Row(horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.small)) {
        StatusDot(color = color, modifier = Modifier.padding(top = 6.dp))
        Text(
            text = connector.reason?.let { "$label. $it" } ?: label,
            style = WhelkTheme.type.ui(15),
            color = WhelkTheme.colors.foreground,
        )
    }
}

@Composable
private fun ConnectorCard(
    connector: ConnectorSetup,
    nodePresent: Boolean,
    baseUrl: String,
    serverId: String,
    secrets: SecretStore,
    onSaved: () -> Unit,
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val values = remember(connector.id) { mutableStateMapOf<String, String>() }
    var token by remember(connector.id) { mutableStateOf("") }
    var message by remember(connector.id) { mutableStateOf<String?>(null) }
    var failed by remember(connector.id) { mutableStateOf(false) }
    var browserNote by remember(connector.id) { mutableStateOf<String?>(null) }
    val savedMsg = stringResource(R.string.setup_saved)
    val githubMsg = stringResource(R.string.setup_github_connected)
    val checkOk = stringResource(R.string.setup_check_ok)
    val checkBad = stringResource(R.string.setup_check_failed)
    val detectNone = stringResource(R.string.setup_detect_none)
    val detectFacts = stringResource(R.string.setup_detect_facts)
    val foundWord = stringResource(R.string.setup_found)
    val missingWord = stringResource(R.string.setup_missing)

    fun changed(): Map<String, String> =
        connector.fields
            .mapNotNull { field -> values[field.setting]?.let { field to it } }
            .filter { (field, value) -> if (field.secret) value.isNotBlank() else value != field.value }
            .associate { (field, value) -> field.setting to value }

    fun act(block: suspend (ServerModels) -> String?) {
        scope.launch {
            message = null
            failed = false
            val outcome =
                withContext(Dispatchers.IO) { runCatching { block(ServerModels(baseUrl, secrets.apiKey(serverId))) } }
            outcome
                .onSuccess { message = it }
                .onFailure {
                    failed = true
                    message = describeFailure(context, it)
                }
        }
    }

    Column(verticalArrangement = Arrangement.spacedBy(WhelkSpacing.small)) {
        Text(
            text = connector.displayName,
            style = WhelkTheme.type.title(17),
            color = WhelkTheme.colors.foreground,
        )
        if (connector.badged) {
            Text(
                text = stringResource(R.string.setup_third_party),
                style = WhelkTheme.type.ui(13),
                color = WhelkTheme.colors.secondary,
            )
        }
        StatusLine(connector)
        if (connector.needsNode && !nodePresent) {
            Text(
                text = stringResource(R.string.setup_node_missing),
                style = WhelkTheme.type.ui(13),
                color = WhelkTheme.colors.failure,
            )
        }
        connector.guide.forEachIndexed { index, step ->
            Text(
                text = stringResource(R.string.setup_step, index + 1, step),
                style = WhelkTheme.type.ui(15),
                color = WhelkTheme.colors.foreground,
            )
        }
        connector.fields.forEach { field ->
            FieldInput(field, values[field.setting] ?: field.value) { values[field.setting] = it }
        }
        if (connector.flow == "github_token") {
            LedgerTextField(
                value = token,
                onValueChange = { token = it },
                placeholder = stringResource(R.string.setup_github_token_hint),
                mono = true,
                visualTransformation = PasswordVisualTransformation(),
            )
        }
        browserNote?.let {
            Text(text = it, style = WhelkTheme.type.data(12), color = WhelkTheme.colors.secondary)
        }
        message?.let {
            Text(
                text = it,
                style = WhelkTheme.type.ui(15),
                color = if (failed) WhelkTheme.colors.failure else WhelkTheme.colors.foreground,
            )
        }
        Row(horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.small)) {
            if (connector.fields.isNotEmpty()) {
                OutlineButton(
                    label = stringResource(R.string.save),
                    onClick = {
                        act {
                            it.saveSettings(changed())
                            connector.fields.filter { f -> f.secret }.forEach { f -> values.remove(f.setting) }
                            onSaved()
                            savedMsg
                        }
                    },
                    enabled = changed().isNotEmpty(),
                )
            }
            if (connector.checkable) {
                OutlineButton(
                    label = stringResource(R.string.setup_check),
                    onClick = {
                        act {
                            val result = it.checkConnector(connector.id, changed())
                            if (result.ok) "$checkOk ${result.detail}".trim() else "$checkBad ${result.detail}".trim()
                        }
                    },
                )
            }
            if (connector.flow == "github_token") {
                OutlineButton(
                    label = stringResource(R.string.setup_github_connect),
                    onClick = {
                        act {
                            it.connectGithub(token)
                            token = ""
                            onSaved()
                            githubMsg
                        }
                    },
                    enabled = token.isNotBlank(),
                )
            }
            if (connector.flow == "browser") {
                OutlineButton(
                    label = stringResource(R.string.setup_detect),
                    onClick = {
                        act {
                            val found = it.browserDetect()
                            found.browser?.let { path ->
                                connector.fields.firstOrNull { f -> f.choices.isEmpty() && !f.secret }?.let { f ->
                                    values[f.setting] = path
                                }
                            }
                            browserNote =
                                detectFacts.format(
                                    if (found.node) foundWord else missingWord,
                                    if (found.safaridriver) foundWord else missingWord,
                                )
                            if (found.browser == null) detectNone else null
                        }
                    },
                )
            }
        }
        if (connector.id == "memory" && connector.state == "ready") {
            MemorySection(baseUrl, serverId, secrets)
        }
    }
}

@Composable
private fun MemorySection(
    baseUrl: String,
    serverId: String,
    secrets: SecretStore,
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var open by remember { mutableStateOf(false) }
    var entries by remember { mutableStateOf<List<MemoryEntry>?>(null) }
    var message by remember { mutableStateOf<String?>(null) }
    var failed by remember { mutableStateOf(false) }
    val forgotOne = stringResource(R.string.setup_memory_forgot_one)
    val forgotDerived = stringResource(R.string.setup_memory_forgot_derived)

    suspend fun reload() {
        val outcome =
            withContext(Dispatchers.IO) {
                runCatching { ServerModels(baseUrl, secrets.apiKey(serverId)).memoryEntries() }
            }
        outcome
            .onSuccess { entries = it }
            .onFailure {
                failed = true
                message = describeFailure(context, it)
            }
    }

    OutlineButton(
        label = stringResource(if (open) R.string.setup_memory_hide else R.string.setup_memory_view),
        onClick = {
            open = !open
            if (open && entries == null) scope.launch { reload() }
        },
    )
    if (!open) return
    message?.let {
        Text(
            text = it,
            style = WhelkTheme.type.ui(15),
            color = if (failed) WhelkTheme.colors.failure else WhelkTheme.colors.foreground,
        )
    }
    val rows = entries
    when {
        rows == null ->
            Text(
                text = stringResource(R.string.health_checking),
                style = WhelkTheme.type.ui(15),
                color = WhelkTheme.colors.secondary,
            )
        rows.isEmpty() ->
            Text(
                text = stringResource(R.string.setup_memory_empty),
                style = WhelkTheme.type.ui(15),
                color = WhelkTheme.colors.secondary,
            )
        else -> {
            Text(
                text = stringResource(R.string.setup_memory_note),
                style = WhelkTheme.type.ui(13),
                color = WhelkTheme.colors.secondary,
            )
            rows.forEach { entry ->
                MemoryRow(entry) {
                    message = null
                    failed = false
                    val outcome =
                        withContext(Dispatchers.IO) {
                            runCatching { ServerModels(baseUrl, secrets.apiKey(serverId)).forgetMemory(entry.id) }
                        }
                    outcome
                        .onSuccess { removed ->
                            val derived = (removed.size - 1).coerceAtLeast(0)
                            message = if (derived == 0) forgotOne else forgotDerived.format(derived)
                            reload()
                        }.onFailure {
                            failed = true
                            message = describeFailure(context, it)
                        }
                }
            }
        }
    }
}

@Composable
private fun MemoryRow(
    entry: MemoryEntry,
    onForget: suspend () -> Unit,
) {
    val scope = rememberCoroutineScope()
    val meta =
        buildList {
            add("#${entry.id}")
            if (entry.parentId != null) add(stringResource(R.string.setup_memory_derived))
            if (entry.tags.isNotEmpty()) add(entry.tags.joinToString(" ") { "#$it" })
        }.joinToString("  ")
    Column(verticalArrangement = Arrangement.spacedBy(WhelkSpacing.tight)) {
        Text(text = entry.text, style = WhelkTheme.type.ui(15), color = WhelkTheme.colors.foreground)
        Text(text = meta, style = WhelkTheme.type.data(12), color = WhelkTheme.colors.secondary)
        OutlineButton(
            label = stringResource(R.string.setup_memory_forget),
            onClick = { scope.launch { onForget() } },
        )
    }
}

@Composable
private fun AgentsSection(onManageAgents: () -> Unit) {
    Column(verticalArrangement = Arrangement.spacedBy(WhelkSpacing.small)) {
        LedgerLabel(stringResource(R.string.agent_section_title))
        Text(
            text = stringResource(R.string.agent_section_footer),
            style = WhelkTheme.type.ui(13),
            color = WhelkTheme.colors.secondary,
        )
        OutlineButton(
            label = stringResource(R.string.agent_manage),
            onClick = onManageAgents,
            modifier = Modifier.testTag("connector-agents-manage"),
        )
    }
}

@Composable
private fun BrainSection(
    baseUrl: String,
    serverId: String,
    secrets: SecretStore,
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var open by remember { mutableStateOf(false) }
    var episodes by remember { mutableStateOf<List<BrainEpisode>?>(null) }
    var message by remember { mutableStateOf<String?>(null) }
    var failed by remember { mutableStateOf(false) }
    var confirming by remember { mutableStateOf<BrainEpisode?>(null) }
    val forgot = stringResource(R.string.setup_brain_forgot)

    suspend fun reload() {
        val outcome =
            withContext(Dispatchers.IO) {
                runCatching { ServerModels(baseUrl, secrets.apiKey(serverId)).brainEpisodes() }
            }
        outcome
            .onSuccess { episodes = it }
            .onFailure {
                failed = true
                message = describeFailure(context, it)
            }
    }

    OutlineButton(
        label = stringResource(if (open) R.string.setup_brain_hide else R.string.setup_brain_view),
        onClick = {
            open = !open
            if (open && episodes == null) scope.launch { reload() }
        },
    )
    if (!open) return
    message?.let {
        Text(
            text = it,
            style = WhelkTheme.type.ui(15),
            color = if (failed) WhelkTheme.colors.failure else WhelkTheme.colors.foreground,
        )
    }
    val rows = episodes
    when {
        rows == null ->
            Text(
                text = stringResource(R.string.health_checking),
                style = WhelkTheme.type.ui(15),
                color = WhelkTheme.colors.secondary,
            )
        rows.isEmpty() ->
            Text(
                text = stringResource(R.string.setup_brain_empty),
                style = WhelkTheme.type.ui(15),
                color = WhelkTheme.colors.secondary,
            )
        else -> {
            Text(
                text = stringResource(R.string.setup_brain_note),
                style = WhelkTheme.type.ui(13),
                color = WhelkTheme.colors.secondary,
            )
            rows.forEach { episode ->
                BrainRow(episode) { confirming = episode }
            }
        }
    }
    confirming?.let { episode ->
        AlertDialog(
            onDismissRequest = { confirming = null },
            confirmButton = {
                TextButton(onClick = {
                    confirming = null
                    scope.launch {
                        message = null
                        failed = false
                        val outcome =
                            withContext(Dispatchers.IO) {
                                runCatching {
                                    ServerModels(baseUrl, secrets.apiKey(serverId)).forgetBrainEpisode(episode.uuid)
                                }
                            }
                        outcome
                            .onSuccess { said ->
                                message = said.ifEmpty { forgot }
                                reload()
                            }.onFailure {
                                failed = true
                                message = describeFailure(context, it)
                            }
                    }
                }) { Text(stringResource(R.string.setup_brain_forget)) }
            },
            dismissButton = {
                TextButton(onClick = { confirming = null }) { Text(stringResource(R.string.cancel)) }
            },
            title = { Text(stringResource(R.string.setup_brain_confirm_title)) },
            text = { Text(stringResource(R.string.setup_brain_confirm_message)) },
        )
    }
}

@Composable
private fun StyleSection(
    baseUrl: String,
    serverId: String,
    secrets: SecretStore,
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var open by remember { mutableStateOf(false) }
    var view by remember { mutableStateOf<StyleProfileView?>(null) }
    var draft by remember { mutableStateOf("") }
    var message by remember { mutableStateOf<String?>(null) }
    var failed by remember { mutableStateOf(false) }
    var busy by remember { mutableStateOf(false) }
    var confirmingDelete by remember { mutableStateOf(false) }
    val savedText = stringResource(R.string.setup_style_saved)
    val deletedText = stringResource(R.string.setup_style_deleted)
    val emptyWarn = stringResource(R.string.setup_style_empty_warn)
    val rebuiltTemplate = stringResource(R.string.setup_style_rebuilt)

    suspend fun reload() {
        val outcome =
            withContext(Dispatchers.IO) {
                runCatching { ServerModels(baseUrl, secrets.apiKey(serverId)).styleProfile() }
            }
        outcome
            .onSuccess {
                view = it
                draft = it.profile.orEmpty()
            }.onFailure {
                failed = true
                message = describeFailure(context, it)
            }
    }

    OutlineButton(
        label = stringResource(if (open) R.string.setup_style_hide else R.string.setup_style_view),
        onClick = {
            open = !open
            if (open && view == null) scope.launch { reload() }
        },
    )
    if (!open) return
    val loaded = view
    if (loaded == null) {
        Text(
            text = stringResource(R.string.health_checking),
            style = WhelkTheme.type.ui(15),
            color = WhelkTheme.colors.secondary,
        )
    } else {
        Text(
            text = stringResource(if (loaded.enabled) R.string.setup_style_note else R.string.setup_style_off),
            style = WhelkTheme.type.ui(13),
            color = WhelkTheme.colors.secondary,
        )
        LedgerTextField(
            value = draft,
            onValueChange = { draft = it },
            placeholder = stringResource(R.string.setup_style_placeholder),
            singleLine = false,
        )
        if (loaded.profile != null) {
            Text(
                text =
                    if (loaded.edited) {
                        stringResource(R.string.setup_style_edited)
                    } else {
                        stringResource(R.string.setup_style_built, loaded.sampleSize)
                    },
                style = WhelkTheme.type.data(12),
                color = WhelkTheme.colors.secondary,
            )
        }
    }
    message?.let {
        Text(
            text = it,
            style = WhelkTheme.type.ui(15),
            color = if (failed) WhelkTheme.colors.failure else WhelkTheme.colors.foreground,
        )
    }
    if (loaded != null) {
        Row(horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.small)) {
            OutlineButton(
                label = stringResource(R.string.setup_style_rebuild),
                enabled = loaded.enabled && !busy,
                onClick = {
                    scope.launch {
                        busy = true
                        message = null
                        failed = false
                        val outcome =
                            withContext(Dispatchers.IO) {
                                runCatching { ServerModels(baseUrl, secrets.apiKey(serverId)).rebuildStyleProfile() }
                            }
                        outcome
                            .onSuccess { count ->
                                message = rebuiltTemplate.format(count)
                                reload()
                            }.onFailure {
                                failed = true
                                message = describeFailure(context, it)
                            }
                        busy = false
                    }
                },
            )
            OutlineButton(
                label = stringResource(R.string.save),
                enabled = !busy,
                onClick = {
                    if (draft.isBlank()) {
                        failed = true
                        message = emptyWarn
                    } else {
                        scope.launch {
                            busy = true
                            message = null
                            failed = false
                            val outcome =
                                withContext(Dispatchers.IO) {
                                    runCatching {
                                        ServerModels(baseUrl, secrets.apiKey(serverId)).writeStyleProfile(draft.trim())
                                    }
                                }
                            outcome
                                .onSuccess {
                                    message = savedText
                                    reload()
                                }.onFailure {
                                    failed = true
                                    message = describeFailure(context, it)
                                }
                            busy = false
                        }
                    }
                },
            )
            OutlineButton(
                label = stringResource(R.string.setup_style_delete),
                enabled = !busy && loaded.profile != null,
                destructive = true,
                onClick = { confirmingDelete = true },
            )
        }
    }
    if (confirmingDelete) {
        AlertDialog(
            onDismissRequest = { confirmingDelete = false },
            confirmButton = {
                TextButton(onClick = {
                    confirmingDelete = false
                    scope.launch {
                        busy = true
                        message = null
                        failed = false
                        val outcome =
                            withContext(Dispatchers.IO) {
                                runCatching { ServerModels(baseUrl, secrets.apiKey(serverId)).deleteStyleProfile() }
                            }
                        outcome
                            .onSuccess {
                                draft = ""
                                message = deletedText
                                reload()
                            }.onFailure {
                                failed = true
                                message = describeFailure(context, it)
                            }
                        busy = false
                    }
                }) { Text(stringResource(R.string.setup_style_delete)) }
            },
            dismissButton = {
                TextButton(onClick = { confirmingDelete = false }) { Text(stringResource(R.string.cancel)) }
            },
            title = { Text(stringResource(R.string.setup_style_delete_title)) },
            text = { Text(stringResource(R.string.setup_style_delete_message)) },
        )
    }
}

@Composable
private fun BrainRow(
    episode: BrainEpisode,
    onForget: () -> Unit,
) {
    Column(verticalArrangement = Arrangement.spacedBy(WhelkSpacing.tight)) {
        Text(text = episode.text, style = WhelkTheme.type.ui(15), color = WhelkTheme.colors.foreground)
        if (episode.label.isNotEmpty()) {
            Text(text = episode.label, style = WhelkTheme.type.data(12), color = WhelkTheme.colors.secondary)
        }
        OutlineButton(
            label = stringResource(R.string.setup_brain_forget),
            onClick = onForget,
        )
    }
}

@Composable
private fun FieldInput(
    field: SetupField,
    value: String,
    onChange: (String) -> Unit,
) {
    Column(verticalArrangement = Arrangement.spacedBy(WhelkSpacing.tight)) {
        LedgerLabel(field.label)
        when {
            field.choices.isNotEmpty() -> ChoiceField(field, value, onChange)
            else ->
                LedgerTextField(
                    value = value,
                    onValueChange = onChange,
                    placeholder =
                        if (field.secret && field.isSet) {
                            stringResource(R.string.setup_secret_set)
                        } else {
                            field.placeholder
                        },
                    label = field.label,
                    mono = true,
                    visualTransformation =
                        if (field.secret) PasswordVisualTransformation() else VisualTransformation.None,
                )
        }
    }
}

@Composable
private fun ChoiceField(
    field: SetupField,
    value: String,
    onChange: (String) -> Unit,
) {
    var open by remember { mutableStateOf(false) }
    Box {
        OutlineButton(
            label = value.takeIf { it in field.choices } ?: field.choices.first(),
            onClick = { open = true },
        )
        DropdownMenu(expanded = open, onDismissRequest = { open = false }) {
            field.choices.forEach { choice ->
                DropdownMenuItem(
                    text = { Text(choice, style = WhelkTheme.type.data(14), color = WhelkTheme.colors.foreground) },
                    onClick = {
                        onChange(choice)
                        open = false
                    },
                )
            }
        }
    }
}

@Composable
private fun McpSection(
    servers: List<McpServerRow>,
    baseUrl: String,
    serverId: String,
    secrets: SecretStore,
    onChanged: () -> Unit,
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var id by remember { mutableStateOf("") }
    var url by remember { mutableStateOf("") }
    var bearer by remember { mutableStateOf("") }
    var seats by remember { mutableStateOf(false) }
    var message by remember { mutableStateOf<String?>(null) }
    var failed by remember { mutableStateOf(false) }
    val restartMsg = stringResource(R.string.setup_mcp_restart)

    fun act(block: (ServerModels) -> Unit) {
        scope.launch {
            failed = false
            message = null
            val outcome =
                withContext(Dispatchers.IO) { runCatching { block(ServerModels(baseUrl, secrets.apiKey(serverId))) } }
            outcome
                .onSuccess {
                    message = restartMsg
                    onChanged()
                }.onFailure {
                    failed = true
                    message = describeFailure(context, it)
                }
        }
    }

    Column(
        Modifier.testTag(MCP_SETUP_TAG),
        verticalArrangement = Arrangement.spacedBy(WhelkSpacing.small),
    ) {
        LedgerLabel(stringResource(R.string.setup_mcp_title))
        if (servers.isEmpty()) {
            Text(
                text = stringResource(R.string.setup_mcp_none),
                style = WhelkTheme.type.ui(15),
                color = WhelkTheme.colors.secondary,
            )
        }
        servers.forEach { server ->
            Column(verticalArrangement = Arrangement.spacedBy(WhelkSpacing.tight)) {
                Text(text = server.id, style = WhelkTheme.type.data(14), color = WhelkTheme.colors.foreground)
                Text(text = server.url, style = WhelkTheme.type.data(12), color = WhelkTheme.colors.secondary)
                if (server.seats) {
                    Text(
                        text = stringResource(R.string.setup_mcp_seats),
                        style = WhelkTheme.type.ui(13),
                        color = WhelkTheme.colors.secondary,
                    )
                }
                server.problem?.let {
                    Text(text = it, style = WhelkTheme.type.ui(13), color = WhelkTheme.colors.failure)
                }
                OutlineButton(
                    label = stringResource(R.string.setup_mcp_remove),
                    onClick = { act { it.removeMcpServer(server.id) } },
                )
            }
        }
        message?.let {
            Text(
                text = it,
                style = WhelkTheme.type.ui(15),
                color = if (failed) WhelkTheme.colors.failure else WhelkTheme.colors.foreground,
            )
        }
        LedgerLabel(stringResource(R.string.setup_mcp_add))
        LedgerTextField(
            value = id,
            onValueChange = { id = it },
            placeholder = stringResource(R.string.setup_mcp_id_hint),
            mono = true,
        )
        LedgerTextField(
            value = url,
            onValueChange = { url = it },
            placeholder = stringResource(R.string.setup_mcp_url_hint),
            mono = true,
        )
        LedgerTextField(
            value = bearer,
            onValueChange = { bearer = it },
            placeholder = stringResource(R.string.setup_mcp_bearer_hint),
            mono = true,
            visualTransformation = PasswordVisualTransformation(),
        )
        Row(
            Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.small),
        ) {
            Text(
                text = stringResource(R.string.setup_mcp_seats_label),
                style = WhelkTheme.type.ui(15),
                color = WhelkTheme.colors.foreground,
                modifier = Modifier.weight(1f),
            )
            Switch(
                checked = seats,
                onCheckedChange = { seats = it },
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
        OutlineButton(
            label = stringResource(R.string.setup_mcp_add_button),
            onClick = {
                act { it.addMcpServer(id, url, bearer, seats) }
                id = ""
                url = ""
                bearer = ""
                seats = false
            },
            enabled = id.isNotBlank() && url.isNotBlank(),
        )
    }
}
