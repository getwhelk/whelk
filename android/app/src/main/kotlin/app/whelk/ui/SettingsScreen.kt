package app.whelk.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.Saver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.RectangleShape
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.disabled
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.window.Dialog
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import app.whelk.BuildConfig
import app.whelk.R
import app.whelk.core.WhelkCore
import app.whelk.core.adapter.startingRungFor
import app.whelk.core.image.ImageDialect
import app.whelk.core.ondevice.OnDeviceEngine
import app.whelk.core.storage.Preset
import app.whelk.core.storage.ServerConfig
import app.whelk.core.storage.ServerKind
import app.whelk.core.storage.ServerUsage
import app.whelk.ui.components.HairlineDivider
import app.whelk.ui.components.LedgerLabel
import app.whelk.ui.components.LedgerRow
import app.whelk.ui.components.LedgerTextField
import app.whelk.ui.components.ManagedNotice
import app.whelk.ui.components.OutlineButton
import app.whelk.ui.components.PrivateByWhelkBadge
import app.whelk.ui.components.SealPill
import app.whelk.ui.components.ServerExposureNotice
import app.whelk.ui.components.TextLink
import app.whelk.ui.setup.SetupState
import app.whelk.ui.theme.WhelkSpacing
import app.whelk.ui.theme.WhelkTheme
import uniffi.whelk_core.AppearanceChoice
import uniffi.whelk_core.DiffPalette
import uniffi.whelk_core.LinkSettingsSection
import uniffi.whelk_core.PinnedRule
import uniffi.whelk_core.RouterTask
import uniffi.whelk_core.RoutingPreference
import uniffi.whelk_core.TeamPolicy
import uniffi.whelk_core.UnitSystem
import uniffi.whelk_core.clearRoutingRule
import uniffi.whelk_core.decodeRoutingRules
import uniffi.whelk_core.encodeRoutingRules
import uniffi.whelk_core.policyAllowsRung
import uniffi.whelk_core.routerTaskKey
import uniffi.whelk_core.serverRouteModel
import uniffi.whelk_core.setRoutingRule
import uniffi.whelk_core.setupApprovalsStored

internal enum class SettingsCategory(
    val tag: String,
    val titleRes: Int,
    val glyph: String,
) {
    WHELK_SERVER("whelkServer", R.string.settings_cat_whelk_server, "▣"),
    INFERENCE("inference", R.string.settings_cat_inference, "▤"),
    MODELS("models", R.string.settings_cat_models, "▥"),
    AGENTS("agents", R.string.settings_cat_agents, "✦"),
    PRESETS("presets", R.string.presets_title, "▦"),
    DEVICES("devices", R.string.settings_cat_devices, "▱"),
    DATA_PRIVACY("dataPrivacy", R.string.settings_cat_data_privacy, "◈"),
    APPEARANCE("appearance", R.string.settings_cat_appearance, "◐"),
    ABOUT("about", R.string.settings_cat_about, "ⓘ"),
}

private val SettingsCategorySaver: Saver<SettingsCategory?, String> =
    Saver(
        save = { it?.name ?: "" },
        restore = { if (it.isEmpty()) null else SettingsCategory.valueOf(it) },
    )

internal fun LinkSettingsSection.toCategory(): SettingsCategory =
    when (this) {
        LinkSettingsSection.SERVER -> SettingsCategory.WHELK_SERVER
        LinkSettingsSection.SYNC -> SettingsCategory.DEVICES
        LinkSettingsSection.APPEARANCE -> SettingsCategory.APPEARANCE
        LinkSettingsSection.PRIVACY -> SettingsCategory.DATA_PRIVACY
    }

@Composable
fun SettingsScreen(
    servers: List<ServerConfig>,
    appearance: AppearanceChoice,
    routing: RoutingPreference,
    onDeviceAvailability: OnDeviceEngine.Availability?,
    onDeviceName: String,
    onDeviceInRoster: Boolean,
    onAddOnDevice: () -> Unit,
    onAppearanceChange: (AppearanceChoice) -> Unit,
    defaultSystemPrompt: String,
    onDefaultSystemPromptChange: (String) -> Unit,
    onRoutingChange: (RoutingPreference) -> Unit,
    onAddServer: () -> Unit,
    onDeleteServer: (ServerConfig) -> Unit,
    canEditServers: Boolean,
    serverUsage: suspend (ServerConfig) -> ServerUsage,
    onOpenUsage: () -> Unit,
    onOpenLicenses: () -> Unit,
    wakeState: WakeState,
    onWakeToggle: (Boolean) -> Unit,
    distributors: List<String> = emptyList(),
    chosenDistributor: String? = null,
    onChooseDistributor: (String) -> Unit = {},
    distributorLabel: (String) -> String = { it },
    onEditServer: (ServerConfig) -> Unit = {},
    haptics: Boolean,
    onHapticsChange: (Boolean) -> Unit,
    blockScreenCapture: Boolean = true,
    onBlockScreenCaptureChange: (Boolean) -> Unit = {},
    routingRules: String = "",
    onRoutingRulesChange: (String) -> Unit = {},
    imageServer: String,
    imageDialect: ImageDialect,
    imageModel: String,
    onImageServerChange: (String) -> Unit,
    onImageDialectChange: (ImageDialect) -> Unit,
    onImageModelChange: (String) -> Unit,
    onBack: () -> Unit,
    modifier: Modifier = Modifier,
    secrets: app.whelk.core.storage.SecretStore,
    settings: app.whelk.settings.WhelkSettings,
    onShareServers: () -> Unit = {},
    onJoinTeam: () -> Unit = {},
    onApprovePartner: () -> Unit = {},
    onInviteSomeone: () -> Unit = {},
    onReviewTools: () -> Unit = {},
    onManageAgents: (String) -> Unit = {},
    canApprovePartner: Boolean = false,
    onLinkDevice: () -> Unit = {},
    section: LinkSettingsSection? = null,
    onSectionShown: () -> Unit = {},
    presets: List<Preset> = emptyList(),
    knownModels: List<String> = emptyList(),
    onStartPreset: (Preset) -> Unit = {},
    onSavePreset: (Preset) -> Unit = {},
    onDeletePreset: (Preset) -> Unit = {},
    onSharePreset: (Preset) -> Unit = {},
    onImportPreset: () -> Unit = {},
) {
    val uriHandler = LocalUriHandler.current
    var pendingRemoval by remember { mutableStateOf<ServerConfig?>(null) }
    var pendingUsage by remember { mutableStateOf<ServerUsage?>(null) }
    LaunchedEffect(pendingRemoval) {
        pendingUsage = pendingRemoval?.let { serverUsage(it) }
    }

    var selected by rememberSaveable(stateSaver = SettingsCategorySaver) {
        mutableStateOf<SettingsCategory?>(null)
    }
    LaunchedEffect(section) {
        section?.let {
            selected = it.toCategory()
            onSectionShown()
        }
    }

    val serversState = settingsServersState(servers, canEditServers)
    val managedPolicy by settings.managedPolicy.collectAsState()
    val teamPolicy by settings.policy.collectAsState()
    val lockedNotice =
        managedPolicy?.takeIf { it.lockServers }?.let {
            stringResource(R.string.policy_managed_servers, it.setBy.orEmpty())
        }
    val hasChatEndpoint =
        servers.any { it.kind.isChatBackend && !it.kind.isAgentBackend } || onDeviceAvailability.isAddable()

    Column(
        modifier
            .fillMaxSize()
            .background(WhelkTheme.colors.background)
            .statusBarsPadding()
            .verticalScroll(rememberScrollState()),
    ) {
        Row(
            Modifier
                .fillMaxWidth()
                .padding(horizontal = WhelkSpacing.large, vertical = WhelkSpacing.medium),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.medium),
        ) {
            TextLink(
                text = stringResource(R.string.back),
                onClick = { if (selected == null) onBack() else selected = null },
            )
            Text(
                text = selected?.let { stringResource(it.titleRes) } ?: stringResource(R.string.settings),
                style = WhelkTheme.type.ui(17),
                color = WhelkTheme.colors.foreground,
            )
        }
        HairlineDivider()

        when (selected) {
            null ->
                SettingsCategory.entries.forEach { category ->
                    CategoryRow(category) { selected = category }
                }

            SettingsCategory.WHELK_SERVER ->
                WhelkServerDetail(
                    serversState = serversState,
                    canEditServers = canEditServers,
                    lockedNotice = lockedNotice,
                    canApprovePartner = canApprovePartner,
                    secrets = secrets,
                    onEditServer = onEditServer,
                    onRemove = { pendingRemoval = it },
                    onAddServer = onAddServer,
                    onReviewTools = onReviewTools,
                    onManageAgents = onManageAgents,
                    onApprovePartner = onApprovePartner,
                    onShareServers = onShareServers,
                )

            SettingsCategory.INFERENCE ->
                InferenceDetail(
                    serversState = serversState,
                    canEditServers = canEditServers,
                    lockedNotice = lockedNotice,
                    cloudNotice =
                        managedPolicy?.takeIf { !it.allowCloud }?.let {
                            stringResource(R.string.policy_managed_no_cloud, it.setBy.orEmpty())
                        },
                    onEditServer = onEditServer,
                    onRemove = { pendingRemoval = it },
                    onAddServer = onAddServer,
                    onDeviceAvailability = onDeviceAvailability,
                    onDeviceName = onDeviceName,
                    onDeviceInRoster = onDeviceInRoster,
                    onAddOnDevice = onAddOnDevice,
                    imageServer = imageServer,
                    imageDialect = imageDialect,
                    imageModel = imageModel,
                    onImageServerChange = onImageServerChange,
                    onImageDialectChange = onImageDialectChange,
                    onImageModelChange = onImageModelChange,
                )

            SettingsCategory.MODELS ->
                ModelsDetail(
                    servers = servers,
                    hasChatEndpoint = hasChatEndpoint,
                    routing = routing,
                    onRoutingChange = onRoutingChange,
                    onDeviceAvailability = onDeviceAvailability,
                    settings = settings,
                    routingRules = routingRules,
                    onRoutingRulesChange = onRoutingRulesChange,
                )

            SettingsCategory.AGENTS ->
                AgentsDetail(
                    serversState = serversState,
                    canEditServers = canEditServers,
                    lockedNotice = lockedNotice,
                    teamPolicy = teamPolicy,
                    autonomyNotice =
                        managedPolicy?.takeIf { it.autonomyCeiling != null }?.let {
                            stringResource(R.string.policy_managed_autonomy, it.setBy.orEmpty())
                        },
                    onEditServer = onEditServer,
                    onRemove = { pendingRemoval = it },
                    onAddServer = onAddServer,
                    hasChatEndpoint = hasChatEndpoint,
                    settings = settings,
                    wakeState = wakeState,
                    onWakeToggle = onWakeToggle,
                    distributors = distributors,
                    chosenDistributor = chosenDistributor,
                    onChooseDistributor = onChooseDistributor,
                    distributorLabel = distributorLabel,
                    defaultSystemPrompt = defaultSystemPrompt,
                    onDefaultSystemPromptChange = onDefaultSystemPromptChange,
                )

            SettingsCategory.PRESETS ->
                PresetsDetail(
                    presets = presets,
                    knownModels = knownModels,
                    onStart = onStartPreset,
                    onSave = onSavePreset,
                    onDelete = onDeletePreset,
                    onShare = onSharePreset,
                    onImport = onImportPreset,
                )

            SettingsCategory.DEVICES -> {
                PrivateNetworkSection()
                SyncSection(onLinkDevice = onLinkDevice)
                SeatStatusSection(
                    secrets = secrets,
                    settings = settings,
                    onJoin = onJoinTeam,
                    onInvite = onInviteSomeone.takeIf { canApprovePartner },
                )
            }

            SettingsCategory.DATA_PRIVACY ->
                DataPrivacyDetail(
                    retentionNotice =
                        managedPolicy?.let { managed ->
                            managed.retentionDays?.toInt()?.let { days ->
                                pluralStringResource(
                                    R.plurals.policy_managed_retention,
                                    days,
                                    managed.setBy.orEmpty(),
                                    days,
                                )
                            }
                        },
                    onOpenUsage = onOpenUsage,
                    blockScreenCapture = blockScreenCapture,
                    onBlockScreenCaptureChange = onBlockScreenCaptureChange,
                )

            SettingsCategory.APPEARANCE ->
                AppearanceDetail(
                    appearance = appearance,
                    onAppearanceChange = onAppearanceChange,
                    settings = settings,
                    haptics = haptics,
                    onHapticsChange = onHapticsChange,
                )

            SettingsCategory.ABOUT ->
                AboutDetail(
                    onOpenLicenses = onOpenLicenses,
                    uriHandler = uriHandler,
                )
        }
    }

    pendingRemoval?.let { server ->
        RemoveServerDialog(
            server = server,
            usage = pendingUsage,
            onConfirm = {
                onDeleteServer(server)
                pendingRemoval = null
            },
            onDismiss = { pendingRemoval = null },
        )
    }
}

@Composable
private fun CategoryRow(
    category: SettingsCategory,
    onClick: () -> Unit,
) {
    Row(
        Modifier
            .fillMaxWidth()
            .clickable(role = Role.Button, onClick = onClick)
            .testTag("settings-category-${category.tag}")
            .padding(horizontal = WhelkSpacing.large, vertical = WhelkSpacing.medium),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.medium),
    ) {
        Text(
            text = category.glyph,
            style = WhelkTheme.type.ui(17),
            color = WhelkTheme.colors.accent,
        )
        Text(
            text = stringResource(category.titleRes),
            style = WhelkTheme.type.ui(17),
            color = WhelkTheme.colors.foreground,
            modifier = Modifier.weight(1f),
        )
        Text(
            text = "›",
            style = WhelkTheme.type.ui(17),
            color = WhelkTheme.colors.secondary,
        )
    }
    HairlineDivider()
}

@Composable
private fun SectionHeader(
    label: String,
    help: String? = null,
) {
    var open by remember { mutableStateOf(false) }
    Row(
        Modifier
            .fillMaxWidth()
            .padding(WhelkSpacing.large),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        LedgerLabel(label, Modifier.weight(1f))
        if (help != null) {
            Text(
                text = "ⓘ",
                style = WhelkTheme.type.ui(15),
                color = WhelkTheme.colors.accent,
                modifier =
                    Modifier
                        .clickable(role = Role.Button) { open = true }
                        .testTag("section-help-$label"),
            )
        }
    }
    HairlineDivider()
    if (open && help != null) {
        Dialog(onDismissRequest = { open = false }) {
            Column(
                Modifier
                    .background(WhelkTheme.colors.surface, RectangleShape)
                    .border(WhelkSpacing.hairline, WhelkTheme.colors.hairlineEmphasis, RectangleShape)
                    .padding(WhelkSpacing.large),
                verticalArrangement = Arrangement.spacedBy(WhelkSpacing.medium),
            ) {
                Text(
                    text = help,
                    style = WhelkTheme.type.ui(15),
                    color = WhelkTheme.colors.foreground,
                )
                OutlineButton(label = stringResource(R.string.help_close), onClick = { open = false })
            }
        }
    }
}

@Composable
private fun WhelkServerDetail(
    serversState: SettingsServersState,
    canEditServers: Boolean,
    lockedNotice: String?,
    canApprovePartner: Boolean,
    secrets: app.whelk.core.storage.SecretStore,
    onEditServer: (ServerConfig) -> Unit,
    onRemove: (ServerConfig) -> Unit,
    onAddServer: () -> Unit,
    onReviewTools: () -> Unit,
    onManageAgents: (String) -> Unit,
    onApprovePartner: () -> Unit,
    onShareServers: () -> Unit,
) {
    val whelkServers = serversState.ownServers.filter { it.kind == ServerKind.WHELK_DAEMON }
    SectionHeader(
        stringResource(R.string.settings_cat_whelk_server),
        help =
            if (canEditServers) {
                stringResource(
                    R.string.whelk_server_help,
                )
            } else {
                lockedNotice ?: stringResource(R.string.policy_roster_locked)
            },
    )
    lockedNotice?.let { ManagedNotice(it, tag = "servers-managed") }
    whelkServers.forEach { server ->
        ServerRow(server = server, canEditServers = canEditServers, onEditServer = onEditServer, onRemove = {
            onRemove(server)
        })
        ServerHealthPanel(server.baseUrl, server.id, secrets)
        ConnectorSetupPanel(server.baseUrl, server.id, secrets, onManageAgents = onManageAgents)
        HairlineDivider()
    }
    if (canEditServers) {
        Column(Modifier.padding(WhelkSpacing.large)) {
            OutlineButton(
                label = stringResource(R.string.add_whelk_server),
                onClick = onAddServer,
                modifier = Modifier.testTag("add-server-button"),
            )
        }
        HairlineDivider()
    }

    serversState.sharedRosters.forEach { (team, shared) ->
        SectionHeader(stringResource(R.string.roster_shared_by, team))
        shared.forEach { server ->
            ServerRow(
                server = server,
                canEditServers = canEditServers,
                onEditServer = {},
                onRemove = { onRemove(server) },
            )
            if (server.kind == ServerKind.WHELK_DAEMON) {
                ServerHealthPanel(server.baseUrl, server.id, secrets)
                ConnectorSetupPanel(server.baseUrl, server.id, secrets, onManageAgents = onManageAgents)
            }
            HairlineDivider()
        }
    }

    if (canApprovePartner) {
        SectionHeader(
            stringResource(R.string.whelk_this_server),
            help = stringResource(R.string.settings_your_server_footer),
        )
        Column(
            Modifier.padding(WhelkSpacing.large),
            verticalArrangement = Arrangement.spacedBy(WhelkSpacing.small),
        ) {
            OutlineButton(label = stringResource(R.string.tools_settings_button), onClick = onReviewTools)
            OutlineButton(label = stringResource(R.string.settings_approve_partner), onClick = onApprovePartner)
        }
        HairlineDivider()
    }

    if (canEditServers) {
        SectionHeader(stringResource(R.string.pair_share), help = stringResource(R.string.pair_share_note))
        Column(Modifier.padding(WhelkSpacing.large)) {
            OutlineButton(label = stringResource(R.string.pair_share), onClick = onShareServers)
        }
    }
}

@Composable
private fun InferenceDetail(
    serversState: SettingsServersState,
    canEditServers: Boolean,
    lockedNotice: String?,
    cloudNotice: String?,
    onEditServer: (ServerConfig) -> Unit,
    onRemove: (ServerConfig) -> Unit,
    onAddServer: () -> Unit,
    onDeviceAvailability: OnDeviceEngine.Availability?,
    onDeviceName: String,
    onDeviceInRoster: Boolean,
    onAddOnDevice: () -> Unit,
    imageServer: String,
    imageDialect: ImageDialect,
    imageModel: String,
    onImageServerChange: (String) -> Unit,
    onImageDialectChange: (ImageDialect) -> Unit,
    onImageModelChange: (String) -> Unit,
) {
    val sources = serversState.ownServers.filter { it.kind.isChatBackend && !it.kind.isAgentBackend }
    SectionHeader(
        stringResource(R.string.settings_cat_inference),
        help =
            if (canEditServers) {
                stringResource(
                    R.string.inference_help,
                )
            } else {
                lockedNotice ?: stringResource(R.string.policy_roster_locked)
            },
    )
    lockedNotice?.let { ManagedNotice(it, tag = "inference-managed") }
    cloudNotice?.let { ManagedNotice(it, tag = "inference-cloud-managed") }
    sources.forEach { server ->
        ServerRow(server = server, canEditServers = canEditServers, onEditServer = onEditServer, onRemove = {
            onRemove(server)
        })
        HairlineDivider()
    }
    if (canEditServers) {
        Column(
            Modifier.padding(WhelkSpacing.large),
            verticalArrangement = Arrangement.spacedBy(WhelkSpacing.small),
        ) {
            OutlineButton(
                label = stringResource(R.string.add_inference_source),
                onClick = onAddServer,
                modifier = Modifier.testTag("add-inference-button"),
            )
            if (!onDeviceInRoster && onDeviceAvailability != null) {
                Text(
                    text = onDeviceName,
                    style = WhelkTheme.type.ui(15),
                    color = WhelkTheme.colors.foreground,
                )
                Text(
                    text = onDeviceAvailability.describe(),
                    style = WhelkTheme.type.ui(13),
                    color = WhelkTheme.colors.secondary,
                )
                if (onDeviceAvailability.isAddable()) {
                    OutlineButton(label = stringResource(R.string.on_device_add), onClick = onAddOnDevice)
                }
            }
        }
        HairlineDivider()

        SectionHeader(
            stringResource(R.string.images_generation_label),
            help = stringResource(R.string.images_server_help),
        )
        Column(
            Modifier.padding(WhelkSpacing.large),
            verticalArrangement = Arrangement.spacedBy(WhelkSpacing.small),
        ) {
            LedgerTextField(
                value = imageServer,
                onValueChange = onImageServerChange,
                placeholder = stringResource(R.string.images_server_hint),
                label = stringResource(R.string.images_server_label),
                mono = true,
                keyboardType = KeyboardType.Uri,
            )
            ServerExposureNotice(imageServer)
            LedgerTextField(
                value = imageModel,
                onValueChange = onImageModelChange,
                placeholder = stringResource(R.string.images_model_placeholder),
                label = stringResource(R.string.images_model_label),
                mono = true,
            )
        }
        ImageDialect.entries.forEach { dialect ->
            LedgerRow(selected = dialect == imageDialect, onClick = { onImageDialectChange(dialect) }) {
                Text(
                    text = dialect.displayName,
                    style = WhelkTheme.type.ui(17),
                    color = WhelkTheme.colors.foreground,
                )
            }
            HairlineDivider()
        }
    }
}

@Composable
private fun ModelsDetail(
    servers: List<ServerConfig>,
    hasChatEndpoint: Boolean,
    routing: RoutingPreference,
    onRoutingChange: (RoutingPreference) -> Unit,
    onDeviceAvailability: OnDeviceEngine.Availability?,
    settings: app.whelk.settings.WhelkSettings,
    routingRules: String,
    onRoutingRulesChange: (String) -> Unit,
) {
    if (!hasChatEndpoint) {
        SectionHeader(stringResource(R.string.settings_cat_models))
        Text(
            text = stringResource(R.string.models_empty),
            style = WhelkTheme.type.ui(13),
            color = WhelkTheme.colors.secondary,
            modifier = Modifier.padding(WhelkSpacing.large),
        )
        return
    }
    SectionHeader(stringResource(R.string.models_which_answers), help = stringResource(R.string.routing_rules_footer))
    val onDeviceTier = onDeviceAvailability.isAddable()
    routingChoices(onDeviceAvailability, routing).forEach { preference ->
        LedgerRow(selected = preference == routing, onClick = { onRoutingChange(preference) }) {
            Column {
                Text(
                    text = preference.label,
                    style = WhelkTheme.type.ui(17),
                    color = WhelkTheme.colors.foreground,
                )
                Text(
                    text = preference.detail(onDeviceTier),
                    style = WhelkTheme.type.ui(13),
                    color = WhelkTheme.colors.foreground,
                )
            }
        }
        HairlineDivider()
    }

    val automaticRouting by settings.automaticRouting.collectAsState()
    LedgerRow(
        selected = false,
        onClick = { settings.setAutomaticRouting(!automaticRouting) },
        role = Role.Switch,
        checked = automaticRouting,
        modifier = Modifier.testTag("automatic-routing-toggle"),
    ) {
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
            Text(
                text = stringResource(R.string.settings_automatic_routing),
                style = WhelkTheme.type.ui(17),
                color = WhelkTheme.colors.foreground,
                modifier = Modifier.weight(1f),
            )
            if (automaticRouting) SealPill(stringResource(R.string.settings_automatic_routing_on))
        }
    }
    HairlineDivider()

    ModelRoutingSection(servers = servers, rulesJson = routingRules, onRulesChange = onRoutingRulesChange)
}

@Composable
private fun AgentsDetail(
    serversState: SettingsServersState,
    canEditServers: Boolean,
    lockedNotice: String?,
    teamPolicy: TeamPolicy,
    autonomyNotice: String?,
    onEditServer: (ServerConfig) -> Unit,
    onRemove: (ServerConfig) -> Unit,
    onAddServer: () -> Unit,
    hasChatEndpoint: Boolean,
    settings: app.whelk.settings.WhelkSettings,
    wakeState: WakeState,
    onWakeToggle: (Boolean) -> Unit,
    distributors: List<String>,
    chosenDistributor: String?,
    onChooseDistributor: (String) -> Unit,
    distributorLabel: (String) -> String,
    defaultSystemPrompt: String,
    onDefaultSystemPromptChange: (String) -> Unit,
) {
    val backends = serversState.ownServers.filter { it.kind.isAgentBackend && it.kind != ServerKind.WHELK_DAEMON }
    val alertQuestion by settings.alertQuestion.collectAsStateWithLifecycle()
    SectionHeader(stringResource(R.string.agents_where_work_runs), help = stringResource(R.string.agents_backends_help))
    lockedNotice?.let { ManagedNotice(it, tag = "agents-managed") }
    backends.forEach { server ->
        ServerRow(server = server, canEditServers = canEditServers, onEditServer = onEditServer, onRemove = {
            onRemove(server)
        })
        HairlineDivider()
    }
    if (canEditServers) {
        Column(Modifier.padding(WhelkSpacing.large)) {
            OutlineButton(
                label = stringResource(R.string.add_work_backend),
                onClick = onAddServer,
                modifier = Modifier.testTag("add-agent-button"),
            )
        }
        HairlineDivider()
    }

    if (hasChatEndpoint) {
        val approvals by settings.approvals.collectAsState()
        SectionHeader(
            stringResource(R.string.settings_approvals_section),
            help = stringResource(R.string.settings_approvals_footer),
        )
        autonomyNotice?.let { ManagedNotice(it, tag = "approvals-managed") }
        SetupState.Approvals.entries.forEach { choice ->
            val allowed = policyAllowsRung(teamPolicy, startingRungFor(choice.core))
            LedgerRow(
                selected = choice.core == approvals,
                onClick = if (allowed) ({ settings.setApprovals(choice.core) }) else null,
                modifier =
                    Modifier
                        .testTag("approval-policy-${setupApprovalsStored(choice.core)}")
                        .then(if (allowed) Modifier else Modifier.semantics { disabled() }),
            ) {
                Column {
                    Text(
                        text = stringResource(choice.label),
                        style = WhelkTheme.type.ui(17),
                        color = if (allowed) WhelkTheme.colors.foreground else WhelkTheme.colors.secondary,
                    )
                    Text(
                        text = stringResource(choice.detail),
                        style = WhelkTheme.type.ui(13),
                        color = WhelkTheme.colors.foreground,
                    )
                }
            }
            HairlineDivider()
        }
    }

    SectionHeader(stringResource(R.string.settings_wakes))
    Column(
        Modifier.padding(WhelkSpacing.large),
        verticalArrangement = Arrangement.spacedBy(WhelkSpacing.small),
    ) {
        Text(
            text = stringResource(R.string.wake_settings_title),
            style = WhelkTheme.type.ui(17),
            color = WhelkTheme.colors.foreground,
        )
        Text(
            text =
                when (wakeState) {
                    is WakeState.NoServer -> stringResource(R.string.wake_no_server)
                    is WakeState.NoDistributor -> stringResource(R.string.wake_no_distributor)
                    is WakeState.Off -> stringResource(R.string.wake_off)
                    is WakeState.Pending -> stringResource(R.string.wake_pending)
                    is WakeState.Unconfirmed -> stringResource(R.string.wake_unconfirmed)
                    is WakeState.On -> stringResource(R.string.wake_registered)
                },
            style = WhelkTheme.type.ui(13),
            color = WhelkTheme.colors.foreground,
        )
        (wakeState as? WakeState.On)?.let { on ->
            Text(
                text = on.endpoint,
                style = WhelkTheme.type.data(11),
                color = WhelkTheme.colors.secondary,
            )
            if (!on.notificationsAllowed) {
                Text(
                    text = stringResource(R.string.wake_notifications_blocked),
                    style = WhelkTheme.type.ui(13),
                    color = WhelkTheme.colors.failure,
                )
            }
        }
        val on = wakeState is WakeState.On || wakeState is WakeState.Unconfirmed
        if (!on && wakeState !is WakeState.NoServer && distributors.size > 1) {
            Text(
                text = stringResource(R.string.wake_choose_distributor),
                style = WhelkTheme.type.ui(13),
                color = WhelkTheme.colors.secondary,
            )
            distributors.forEach { distributor ->
                LedgerRow(selected = distributor == chosenDistributor, onClick = { onChooseDistributor(distributor) }) {
                    Text(
                        text = distributorLabel(distributor),
                        style = WhelkTheme.type.ui(15),
                        color = WhelkTheme.colors.foreground,
                    )
                }
            }
        }
        if (wakeState !is WakeState.NoDistributor && wakeState !is WakeState.NoServer) {
            Row {
                OutlineButton(
                    label = stringResource(if (on) R.string.wake_turn_off else R.string.wake_turn_on),
                    onClick = { onWakeToggle(!on) },
                )
            }
        }
        HairlineDivider()
        LedgerRow(
            selected = false,
            onClick = { settings.setAlertQuestion(!alertQuestion) },
            role = Role.Switch,
            checked = alertQuestion,
        ) {
            Text(
                text = stringResource(R.string.settings_alert_question),
                style = WhelkTheme.type.ui(17),
                color = WhelkTheme.colors.foreground,
            )
        }
    }
    HairlineDivider()

    SectionHeader(
        stringResource(R.string.agents_starting_instructions),
        help = stringResource(R.string.settings_default_prompt_footer),
    )
    Column(Modifier.padding(WhelkSpacing.large)) {
        LedgerTextField(
            value = defaultSystemPrompt,
            onValueChange = onDefaultSystemPromptChange,
            placeholder = stringResource(R.string.settings_default_prompt_hint),
            singleLine = false,
        )
    }
}

@Composable
private fun DataPrivacyDetail(
    retentionNotice: String?,
    onOpenUsage: () -> Unit,
    blockScreenCapture: Boolean,
    onBlockScreenCaptureChange: (Boolean) -> Unit,
) {
    SectionHeader(stringResource(R.string.usage_title))
    Column(Modifier.padding(WhelkSpacing.large)) {
        TextLink(
            text = stringResource(R.string.settings_usage_detail),
            onClick = onOpenUsage,
            modifier = Modifier.testTag("settings-usage-link"),
        )
    }
    HairlineDivider()

    RecordArchiveSection()

    retentionNotice?.let {
        SectionHeader(stringResource(R.string.policy_retention_label))
        ManagedNotice(it, tag = "retention-managed")
        HairlineDivider()
    }

    SectionHeader(stringResource(R.string.settings_privacy), help = stringResource(R.string.privacy_capture_note))
    LedgerRow(
        selected = false,
        onClick = { onBlockScreenCaptureChange(!blockScreenCapture) },
        role = Role.Switch,
        checked = blockScreenCapture,
    ) {
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
            Text(
                text = stringResource(R.string.privacy_capture_label),
                style = WhelkTheme.type.ui(17),
                color = WhelkTheme.colors.foreground,
                modifier = Modifier.weight(1f),
            )
            if (blockScreenCapture) SealPill(stringResource(R.string.privacy_capture_on))
        }
    }
    HairlineDivider()
    Column(
        Modifier.padding(WhelkSpacing.large),
        verticalArrangement = Arrangement.spacedBy(WhelkSpacing.small),
    ) {
        PrivateByWhelkBadge()
        listOf(
            "Whelk talks to the servers you configure and to nothing else.",
            "No analytics, and no account to use Whelk.",
            if (BuildConfig.HAS_NANO_TIER) {
                "No third-party services, except the on-device model tier, which uses Google's ML Kit."
            } else {
                "No third-party services. This build is checked for them."
            },
            "Your conversations are stored encrypted on this device. They sync only through a " +
                "server you run, and only when you turn sync on. The key stays on your devices.",
        ).forEach {
            Text(
                text = it,
                style = WhelkTheme.type.ui(15),
                color = WhelkTheme.colors.foreground,
            )
        }
    }
}

@Composable
private fun AppearanceDetail(
    appearance: AppearanceChoice,
    onAppearanceChange: (AppearanceChoice) -> Unit,
    settings: app.whelk.settings.WhelkSettings,
    haptics: Boolean,
    onHapticsChange: (Boolean) -> Unit,
) {
    SectionHeader(
        stringResource(R.string.settings_appearance),
        help = stringResource(R.string.settings_appearance_footer),
    )
    AppearanceChoice.entries.forEach { setting ->
        LedgerRow(selected = setting == appearance, onClick = { onAppearanceChange(setting) }) {
            Text(
                text = setting.label,
                style = WhelkTheme.type.ui(17),
                color = WhelkTheme.colors.foreground,
            )
        }
        HairlineDivider()
    }

    DiffPaletteSection(settings)

    UnitSystemSection(settings)

    SectionHeader(stringResource(R.string.haptics_section))
    LedgerRow(selected = false, onClick = { onHapticsChange(!haptics) }, role = Role.Switch, checked = haptics) {
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
            Text(
                text = stringResource(R.string.haptics_label),
                style = WhelkTheme.type.ui(17),
                color = WhelkTheme.colors.foreground,
                modifier = Modifier.weight(1f),
            )
            if (haptics) SealPill(stringResource(R.string.haptics_on))
        }
    }
    val readAloud by settings.readAloud.collectAsStateWithLifecycle()
    LedgerRow(
        selected = false,
        onClick = { settings.setReadAloud(!readAloud) },
        role = Role.Switch,
        checked = readAloud,
    ) {
        Text(
            text = stringResource(R.string.settings_read_aloud),
            style = WhelkTheme.type.ui(17),
            color = WhelkTheme.colors.foreground,
        )
    }
    HairlineDivider()

    AppIconSection()
}

@Composable
private fun AboutDetail(
    onOpenLicenses: () -> Unit,
    uriHandler: androidx.compose.ui.platform.UriHandler,
) {
    SectionHeader(stringResource(R.string.channel_title))
    Column(
        Modifier.padding(WhelkSpacing.large),
        verticalArrangement = Arrangement.spacedBy(WhelkSpacing.small),
    ) {
        listOfNotNull(
            when (BuildConfig.FLAVOR) {
                "play" -> stringResource(R.string.channel_play)
                "foss" -> stringResource(R.string.channel_foss)
                else -> null
            },
            stringResource(R.string.channel_switch),
            stringResource(R.string.channel_backup),
            stringResource(R.string.channel_export),
        ).forEach {
            Text(
                text = it,
                style = WhelkTheme.type.ui(15),
                color = WhelkTheme.colors.foreground,
            )
        }
        Text(
            // lint-copy: not-user-facing a version string
            text =
                "Whelk ${BuildConfig.VERSION_NAME} (${BuildConfig.VERSION_CODE}) · " +
                    "whelk-core ${WhelkCore.version}",
            style = WhelkTheme.type.data(11),
            color = WhelkTheme.colors.secondary,
        )
        TextLink(
            text = stringResource(R.string.licenses_title),
            onClick = onOpenLicenses,
            modifier = Modifier.testTag("settings-licenses"),
        )
    }
    HairlineDivider()

    SectionHeader(stringResource(R.string.settings_help))
    Column(
        Modifier.padding(WhelkSpacing.large),
        verticalArrangement = Arrangement.spacedBy(WhelkSpacing.small),
    ) {
        listOf(
            "Documentation" to DOCS_URL,
            "Privacy" to PRIVACY_URL,
            "Get help" to SUPPORT_URL,
        ).forEach { (title, url) ->
            TextLink(
                text = title,
                onClick = { uriHandler.openUri(url) },
                modifier = Modifier.testTag("settings-link-$title"),
            )
        }
    }
}

@Composable
private fun ServerRow(
    server: ServerConfig,
    canEditServers: Boolean,
    onEditServer: (ServerConfig) -> Unit,
    onRemove: () -> Unit,
) {
    Row(
        Modifier
            .fillMaxWidth()
            .padding(horizontal = WhelkSpacing.large, vertical = WhelkSpacing.medium),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.small),
    ) {
        Column(
            Modifier
                .weight(1f)
                .clickable(
                    enabled = canEditServers && !server.kind.isOnDevice && server.sharedFrom == null,
                    role = Role.Button,
                ) { onEditServer(server) },
        ) {
            Row(
                horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.small),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(
                    text = server.name,
                    style = WhelkTheme.type.ui(17),
                    color = WhelkTheme.colors.foreground,
                    modifier = Modifier.weight(1f, fill = false),
                )
                if (server.kind.isChatBackend && !server.kind.isOnDevice && server.cachedModels.isEmpty()) {
                    Text(
                        text = stringResource(R.string.server_health_no_model),
                        style = WhelkTheme.type.data(11),
                        color = WhelkTheme.colors.secondary,
                        modifier = Modifier.testTag("server-health-badge"),
                    )
                }
            }
            Text(
                text = if (server.kind.isOnDevice) "This device" else server.baseUrl,
                style = WhelkTheme.type.data(12),
                color = WhelkTheme.colors.secondary,
            )
            if (!server.kind.isOnDevice) ServerExposureNotice(server.baseUrl)
        }
        if (canEditServers) {
            TextLink(
                text = stringResource(R.string.server_remove),
                onClick = onRemove,
                color = WhelkTheme.colors.failure,
            )
        }
    }
}

@Composable
private fun RemoveServerDialog(
    server: ServerConfig,
    usage: ServerUsage?,
    onConfirm: () -> Unit,
    onDismiss: () -> Unit,
) {
    Dialog(onDismissRequest = onDismiss) {
        Column(
            Modifier
                .background(WhelkTheme.colors.surface, RectangleShape)
                .border(WhelkSpacing.hairline, WhelkTheme.colors.hairlineEmphasis, RectangleShape)
                .padding(WhelkSpacing.large),
            verticalArrangement = Arrangement.spacedBy(WhelkSpacing.medium),
        ) {
            Text(
                text = stringResource(R.string.server_remove_title, server.name),
                style = WhelkTheme.type.title(19),
                color = WhelkTheme.colors.foreground,
            )
            val resources = LocalContext.current.resources
            Text(
                text =
                    when {
                        usage == null -> stringResource(R.string.server_remove_counting)
                        usage.conversations == 0 -> stringResource(R.string.server_remove_unused)
                        usage.armed > 0 ->
                            resources.getQuantityString(
                                R.plurals.server_remove_used,
                                usage.conversations,
                                usage.conversations,
                            ) + " " +
                                resources.getQuantityString(
                                    R.plurals.server_remove_armed_note,
                                    usage.armed,
                                    usage.armed,
                                )
                        else ->
                            resources.getQuantityString(
                                R.plurals.server_remove_used,
                                usage.conversations,
                                usage.conversations,
                            )
                    },
                style = WhelkTheme.type.ui(15),
                color = WhelkTheme.colors.foreground,
            )
            Row(horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.small)) {
                OutlineButton(
                    label = stringResource(R.string.server_remove_cancel),
                    onClick = onDismiss,
                )
                OutlineButton(
                    label = stringResource(R.string.server_remove_confirm),
                    onClick = onConfirm,
                    enabled = usage != null,
                )
            }
        }
    }
}

sealed interface WakeState {
    /** No Whelk Server row on this device: nowhere to send an endpoint. */
    data object NoServer : WakeState

    data object NoDistributor : WakeState

    data object Off : WakeState

    data object Pending : WakeState

    data object Unconfirmed : WakeState

    data class On(
        val endpoint: String,
        val notificationsAllowed: Boolean,
    ) : WakeState
}

@Composable
private fun ModelRoutingSection(
    servers: List<ServerConfig>,
    rulesJson: String,
    onRulesChange: (String) -> Unit,
) {
    val rules = remember(rulesJson) { decodeRoutingRules(rulesJson) }
    val hub = servers.firstOrNull { it.kind == ServerKind.WHELK_DAEMON }
    val choices =
        servers
            .filter { it.kind.isChatBackend && !it.kind.isOnDevice }
            .flatMap { server ->
                val ids = server.cachedModels.map { it.id }.toMutableList()
                server.defaultModel?.let { if (it !in ids) ids.add(0, it) }
                ids.map { model -> Triple(server, model, "${server.name} · $model") }
            }
    LedgerLabel(stringResource(R.string.routing_rules_section), Modifier.padding(WhelkSpacing.large))
    HairlineDivider()
    RouterTask.entries.forEach { task ->
        val id = routerTaskKey(task)
        val label =
            when (task) {
                RouterTask.GENERAL -> stringResource(R.string.routing_task_general)
                RouterTask.CODE -> stringResource(R.string.routing_task_code)
                RouterTask.RESEARCH -> stringResource(R.string.routing_task_research)
            }
        var open by remember { mutableStateOf(false) }
        LedgerRow(selected = false, onClick = { if (hub == null) open = true }, role = Role.Button) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(
                    text = label,
                    style = WhelkTheme.type.ui(17),
                    color = WhelkTheme.colors.foreground,
                    modifier = Modifier.weight(1f),
                )
                val current =
                    if (hub != null) {
                        "${hub.name} · ${serverRouteModel(task)}"
                    } else {
                        rules.firstOrNull { it.task == task }?.let { rule ->
                            val name = servers.firstOrNull { it.id == rule.serverId }?.name ?: rule.serverId
                            "$name · ${rule.model}"
                        } ?: stringResource(R.string.routing_last_used)
                    }
                Box {
                    Text(
                        text = current,
                        style = WhelkTheme.type.data(12),
                        color = WhelkTheme.colors.secondary,
                        modifier = Modifier.testTag("routing-$id"),
                    )
                    DropdownMenu(
                        expanded = open,
                        onDismissRequest = { open = false },
                        containerColor = WhelkTheme.colors.surface,
                    ) {
                        DropdownMenuItem(
                            text = {
                                Text(
                                    stringResource(R.string.routing_last_used),
                                    color = WhelkTheme.colors.foreground,
                                )
                            },
                            onClick = {
                                open = false
                                onRulesChange(encodeRoutingRules(clearRoutingRule(rules, task)))
                            },
                        )
                        choices.forEach { (server, model, text) ->
                            DropdownMenuItem(
                                text = { Text(text, color = WhelkTheme.colors.foreground) },
                                onClick = {
                                    open = false
                                    onRulesChange(
                                        encodeRoutingRules(setRoutingRule(rules, PinnedRule(task, server.id, model))),
                                    )
                                },
                            )
                        }
                    }
                }
            }
        }
        HairlineDivider()
    }
}

private val RoutingPreference.label: String
    get() =
        when (this) {
            RoutingPreference.AUTOMATIC -> "Automatic"
            RoutingPreference.ALWAYS_ON_DEVICE -> "Only on device"
        }

internal data class SharedRoster(
    val team: String,
    val servers: List<ServerConfig>,
)

internal data class SettingsServersState(
    val ownServers: List<ServerConfig>,
    val sharedRosters: List<SharedRoster>,
    val canAddServer: Boolean,
)

internal fun settingsServersState(
    servers: List<ServerConfig>,
    canEditServers: Boolean,
): SettingsServersState =
    SettingsServersState(
        ownServers = servers.filter { it.sharedFrom == null },
        sharedRosters =
            servers
                .filter { it.sharedFrom != null }
                .groupBy { it.sharedFrom.orEmpty() }
                .toSortedMap()
                .map { (team, shared) -> SharedRoster(team, shared) },
        canAddServer = canEditServers,
    )

internal fun routingChoices(
    availability: OnDeviceEngine.Availability?,
    current: RoutingPreference,
): List<RoutingPreference> =
    RoutingPreference.entries.filter {
        it != RoutingPreference.ALWAYS_ON_DEVICE || availability.isAddable() || it == current
    }

internal fun RoutingPreference.detail(onDeviceTier: Boolean): String =
    when (this) {
        RoutingPreference.AUTOMATIC ->
            if (onDeviceTier) {
                "A turn runs where the conversation says. Where it says nothing, your Whelk Server " +
                    "takes it first, then a model server you run, then the on-device model, " +
                    "and a cloud provider last."
            } else {
                "A turn runs where the conversation says. Where it says nothing, your Whelk Server " +
                    "takes it first, then a model server you run, and a cloud provider last."
            }

        RoutingPreference.ALWAYS_ON_DEVICE ->
            "Nothing leaves the device. Turns the on-device model can't take are refused."
    }

@Composable
private fun DiffPaletteSection(settings: app.whelk.settings.WhelkSettings) {
    val current by settings.diffPalette.collectAsStateWithLifecycle()
    LedgerLabel(stringResource(R.string.settings_diff_palette), Modifier.padding(WhelkSpacing.large))
    HairlineDivider()
    DiffPalette.entries.forEach { palette ->
        LedgerRow(selected = palette == current, onClick = { settings.setDiffPalette(palette) }) {
            Text(
                text = stringResource(palette.label),
                style = WhelkTheme.type.ui(17),
                color = WhelkTheme.colors.foreground,
            )
        }
        HairlineDivider()
    }
}

@Composable
private fun UnitSystemSection(settings: app.whelk.settings.WhelkSettings) {
    val current by settings.unitSystem.collectAsStateWithLifecycle()
    LedgerLabel(stringResource(R.string.settings_units), Modifier.padding(WhelkSpacing.large))
    HairlineDivider()
    UnitSystem.entries.forEach { system ->
        LedgerRow(selected = system == current, onClick = { settings.setUnits(system) }) {
            Text(
                text = stringResource(system.label),
                style = WhelkTheme.type.ui(17),
                color = WhelkTheme.colors.foreground,
            )
        }
        HairlineDivider()
    }
}

private val UnitSystem.label: Int
    get() =
        when (this) {
            UnitSystem.SYSTEM -> R.string.units_automatic
            UnitSystem.METRIC -> R.string.units_metric
            UnitSystem.IMPERIAL -> R.string.units_imperial
        }

private val DiffPalette.label: Int
    get() =
        when (this) {
            DiffPalette.DEFAULT -> R.string.diff_palette_default
            DiffPalette.COLORBLIND -> R.string.diff_palette_colorblind
            DiffPalette.HIGH_CONTRAST -> R.string.diff_palette_high_contrast
        }

private val AppearanceChoice.label: String
    get() =
        when (this) {
            AppearanceChoice.DARK -> "Dark"
            AppearanceChoice.PAPER -> "Light"
            AppearanceChoice.SYSTEM -> "System"
        }

internal fun OnDeviceEngine.Availability?.isAddable(): Boolean =
    this is OnDeviceEngine.Availability.Available ||
        this is OnDeviceEngine.Availability.Downloadable

internal fun OnDeviceEngine.Availability?.isReadyNow(): Boolean = this is OnDeviceEngine.Availability.Available

internal fun OnDeviceEngine.Availability?.describe(): String =
    when (this) {
        null -> "Checking."
        is OnDeviceEngine.Availability.Available -> "Ready. Short turns can run without a network."
        is OnDeviceEngine.Availability.Downloadable ->
            "Supported, but the model hasn't downloaded yet."

        is OnDeviceEngine.Availability.Unsupported ->
            when (reason) {
                OnDeviceEngine.Availability.Reason.NOT_IN_THIS_BUILD ->
                    "This build has no on-device model, by design. Turns go to your servers."

                OnDeviceEngine.Availability.Reason.DEVICE_TOO_OLD ->
                    "This device is below the hardware floor for the on-device model."

                OnDeviceEngine.Availability.Reason.BOOTLOADER_UNLOCKED ->
                    "The on-device model refuses to run on an unlocked bootloader. Turns go to your servers."

                OnDeviceEngine.Availability.Reason.AICORE_UNAVAILABLE ->
                    "The system AI service isn't available on this device. Turns go to your servers."

                OnDeviceEngine.Availability.Reason.UNKNOWN ->
                    "The on-device model isn't available on this device."
            }
    }

private const val DOCS_URL = "https://getwhelk.com/docs"
private const val PRIVACY_URL = "https://getwhelk.com/privacy"
private const val SUPPORT_URL = "mailto:hello@getwhelk.com"
