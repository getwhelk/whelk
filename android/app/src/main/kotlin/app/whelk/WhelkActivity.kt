package app.whelk

import android.content.Intent
import android.os.Build
import android.os.Bundle
import android.view.WindowManager
import androidx.activity.ComponentActivity
import androidx.activity.compose.ReportDrawnWhen
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.lifecycleScope
import androidx.lifecycle.viewmodel.compose.viewModel
import androidx.navigation.compose.NavHost
import androidx.navigation.compose.composable
import androidx.navigation.compose.rememberNavController
import app.whelk.agent.PermissionAnswer
import app.whelk.agent.answerParkedPermission
import app.whelk.agent.attachHubSession
import app.whelk.agent.findWatchTarget
import app.whelk.core.adapter.AdapterException
import app.whelk.core.adapter.AnthropicCompatAdapter
import app.whelk.core.adapter.MessageAttachment
import app.whelk.core.adapter.OpenAICompatAdapter
import app.whelk.core.adapter.SeatClient
import app.whelk.core.adapter.WhelkHubAdapter
import app.whelk.core.event.CardEdit
import app.whelk.core.event.SessionEvent
import app.whelk.core.image.ImageDialect
import app.whelk.core.net.OverlayEnrollment
import app.whelk.core.net.overlayProblem
import app.whelk.core.ondevice.OnDeviceEngine
import app.whelk.core.routing.ModelRouter
import app.whelk.core.storage.Conversation
import app.whelk.core.storage.DRAFT_MESSAGE_ID
import app.whelk.core.storage.Preset
import app.whelk.core.storage.Project
import app.whelk.core.storage.ProjectFile
import app.whelk.core.storage.ServerConfig
import app.whelk.core.storage.ServerKind
import app.whelk.core.storage.WhelkRecord
import app.whelk.export.TranscriptExportFile
import app.whelk.net.OverlayConsent
import app.whelk.net.OverlayTunnel
import app.whelk.push.UnifiedPush
import app.whelk.push.WakeNotification
import app.whelk.push.WakeReconcileWorker
import app.whelk.push.WakeRegistration
import app.whelk.seat.JoinOutcome
import app.whelk.settings.managedAllowsSave
import app.whelk.settings.serverListOpen
import app.whelk.ui.AdaptiveWidth
import app.whelk.ui.AddServerFlowScreen
import app.whelk.ui.AddServerScreen
import app.whelk.ui.AgentDetailsScreen
import app.whelk.ui.AgentListScreen
import app.whelk.ui.ApprovePartnerScreen
import app.whelk.ui.ArtifactGalleryScreen
import app.whelk.ui.ConnectionTest
import app.whelk.ui.ConversationAgentState
import app.whelk.ui.ConversationHold
import app.whelk.ui.ConversationListScreen
import app.whelk.ui.ConversationModels
import app.whelk.ui.ConversationPanes
import app.whelk.ui.DatabaseRecoveryScreen
import app.whelk.ui.HubSessionsPhase
import app.whelk.ui.HubSessionsScreen
import app.whelk.ui.HubSpend
import app.whelk.ui.InviteSomeoneScreen
import app.whelk.ui.LicensesScreen
import app.whelk.ui.PaneChrome
import app.whelk.ui.ProjectsScreen
import app.whelk.ui.RecordOpeningScreen
import app.whelk.ui.SeatInviteMade
import app.whelk.ui.SessionPanesSaver
import app.whelk.ui.SettingsScreen
import app.whelk.ui.ShareServersScreen
import app.whelk.ui.ToolEdit
import app.whelk.ui.ToolReviewScreen
import app.whelk.ui.TraceScreen
import app.whelk.ui.UsageScreen
import app.whelk.ui.WaitingForYouScreen
import app.whelk.ui.WakeState
import app.whelk.ui.WatchScreen
import app.whelk.ui.chat.ChatScreen
import app.whelk.ui.chat.ChatViewModel
import app.whelk.ui.chat.MAX_ATTACHMENTS_PER_TURN
import app.whelk.ui.chat.displayMessage
import app.whelk.ui.chat.readAttachment
import app.whelk.ui.describe
import app.whelk.ui.discoverLocalServers
import app.whelk.ui.hubSpend
import app.whelk.ui.setup.SetupApply
import app.whelk.ui.setup.SetupScreen
import app.whelk.ui.setup.SetupState
import app.whelk.ui.setup.setupPresence
import app.whelk.ui.sync.SyncLinkScreen
import app.whelk.ui.theme.WhelkTheme
import app.whelk.ui.workspaceName
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.whelk_core.AppearanceChoice
import uniffi.whelk_core.ArtifactEntry
import uniffi.whelk_core.DocumentArtifact
import uniffi.whelk_core.HubAway
import uniffi.whelk_core.LinkSettingsSection
import uniffi.whelk_core.ModelMetrics
import uniffi.whelk_core.OverlayInvite
import uniffi.whelk_core.PairingCode
import uniffi.whelk_core.PairingProblem
import uniffi.whelk_core.PaneSide
import uniffi.whelk_core.PresetOrigin
import uniffi.whelk_core.PresetProblem
import uniffi.whelk_core.SeatInvite
import uniffi.whelk_core.SessionMode
import uniffi.whelk_core.SetupHub
import uniffi.whelk_core.WaitingList
import uniffi.whelk_core.WatchLink
import uniffi.whelk_core.WhelkLink
import uniffi.whelk_core.decodeSeatInvite
import uniffi.whelk_core.decodeWatchLink
import uniffi.whelk_core.encodePolicy
import uniffi.whelk_core.encodeWatchLink
import uniffi.whelk_core.landsInAConversation
import uniffi.whelk_core.overlayPublicKeyFor
import uniffi.whelk_core.parseWhelkLink
import uniffi.whelk_core.sessionPanesAccentOwner
import uniffi.whelk_core.sessionPanesClose
import uniffi.whelk_core.sessionPanesForget
import uniffi.whelk_core.sessionPanesNew
import uniffi.whelk_core.sessionPanesOpenBeside
import uniffi.whelk_core.sessionPanesSelect
import uniffi.whelk_core.sessionPanesShown

const val ON_DEVICE_SENTINEL_URL = "whelk://on-device"

class WhelkActivity : ComponentActivity() {
    private val shares = MutableStateFlow<SharedPayload?>(null)
    private val seatLinks = MutableStateFlow<String?>(null)
    private val pairLinks = MutableStateFlow<String?>(null)
    private val watchLinks = MutableStateFlow<String?>(null)
    private val links = MutableStateFlow<WhelkLink?>(null)
    private val openConversations = MutableStateFlow<String?>(null)
    private val recordOpen = MutableStateFlow(false)
    private val openWaiting = MutableStateFlow(false)

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val application = application as WhelkApplication
        lifecycleScope.launch {
            application.settings.blockScreenCapture.collect { blocked ->
                if (blocked) {
                    window.setFlags(
                        WindowManager.LayoutParams.FLAG_SECURE,
                        WindowManager.LayoutParams.FLAG_SECURE,
                    )
                } else {
                    window.clearFlags(WindowManager.LayoutParams.FLAG_SECURE)
                }
            }
        }
        TranscriptExportFile.clear(this)
        enableEdgeToEdge()
        if (!consumedShare(savedInstanceState)) {
            lifecycleScope.launch { shares.value = SharedPayload.from(this@WhelkActivity, intent) }
        }
        seatLinks.value = whelkLink(intent, "seat")
        pairLinks.value = whelkLink(intent, "pair")
        watchLinks.value = whelkLink(intent, "watch")
        links.value = whelkRoute(intent)
        val firstCreate = savedInstanceState == null
        if (firstCreate) {
            openConversations.value = intent.getStringExtra(WakeNotification.EXTRA_OPEN_CONVERSATION)
            openWaiting.value = intent.getBooleanExtra(WakeNotification.EXTRA_OPEN_WAITING, false)
        }
        lifecycleScope.launch {
            val container = application.awaitContainer()
            if (firstCreate) {
                withContext(Dispatchers.IO) { LongConversationSeed.seedIfAsked(container, intent) }
            }
            recordOpen.value = true
        }
        setContent {
            val open by recordOpen.collectAsStateWithLifecycle()
            ReportDrawnWhen { open }
            if (open) {
                WhelkApp(
                    shares = shares,
                    seatLinks = seatLinks,
                    pairLinks = pairLinks,
                    watchLinks = watchLinks,
                    links = links,
                    openConversations = openConversations,
                    openWaiting = openWaiting,
                )
            } else {
                RecordOpeningScreen(application.settings)
            }
        }
    }

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        outState.putBoolean(STATE_SHARE_CONSUMED, true)
    }

    private fun consumedShare(savedInstanceState: Bundle?): Boolean =
        savedInstanceState?.getBoolean(STATE_SHARE_CONSUMED) == true

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        lifecycleScope.launch { shares.value = SharedPayload.from(this@WhelkActivity, intent) }
        seatLinks.value = whelkLink(intent, "seat")
        pairLinks.value = whelkLink(intent, "pair")
        watchLinks.value = whelkLink(intent, "watch")
        links.value = whelkRoute(intent)
        openConversations.value = intent.getStringExtra(WakeNotification.EXTRA_OPEN_CONVERSATION)
        openWaiting.value = intent.getBooleanExtra(WakeNotification.EXTRA_OPEN_WAITING, false)
    }

    private fun whelkLink(
        intent: Intent?,
        host: String,
    ): String? {
        if (intent?.action != Intent.ACTION_VIEW) return null
        val data = intent.data ?: return null
        return if (data.scheme == "whelk" && data.host == host) data.toString() else null
    }

    private fun whelkRoute(intent: Intent?): WhelkLink? {
        if (intent?.action != Intent.ACTION_VIEW) return null
        val data = intent.data ?: return null
        return if (data.scheme == "whelk") parseWhelkLink(data.toString()) else null
    }

    private companion object {
        const val STATE_SHARE_CONSUMED = "share_consumed"
    }
}

data class SharedPayload(
    val text: String,
    val attachments: List<MessageAttachment>,
    val refused: Int = 0,
) {
    companion object {
        suspend fun from(
            context: android.content.Context,
            intent: Intent?,
        ): SharedPayload? =
            withContext(Dispatchers.IO) {
                if (intent == null) return@withContext null
                val uris =
                    when (intent.action) {
                        Intent.ACTION_SEND ->
                            listOfNotNull(
                                @Suppress("DEPRECATION")
                                intent.getParcelableExtra<android.net.Uri>(Intent.EXTRA_STREAM),
                            )

                        Intent.ACTION_SEND_MULTIPLE ->
                            @Suppress("DEPRECATION")
                            intent
                                .getParcelableArrayListExtra<android.net.Uri>(Intent.EXTRA_STREAM)
                                .orEmpty()

                        else -> return@withContext null
                    }
                val text = intent.getStringExtra(Intent.EXTRA_TEXT).orEmpty()
                val kept = uris.take(MAX_ATTACHMENTS_PER_TURN)
                val attachments = kept.mapNotNull { readAttachment(context, it) }
                val refused = (uris.size - kept.size) + (kept.size - attachments.size)
                if (text.isBlank() && attachments.isEmpty()) return@withContext null
                SharedPayload(text, attachments, refused)
            }
    }
}

private object Routes {
    const val LIST = "conversations"
    const val CHAT = "chat/{conversationId}"
    const val SETTINGS = "settings"
    const val ADD_SERVER = "add-server"
    const val ADD_SERVER_FLOW = "add-server-flow"
    const val EDIT_SERVER = "edit-server/{serverId}"
    const val ARTIFACTS = "artifacts"
    const val USAGE = "usage"
    const val LICENSES = "licenses"
    const val SHARE_SERVERS = "share-servers"
    const val APPROVE_PARTNER = "approve-partner"
    const val INVITE_SOMEONE = "invite-someone"
    const val TOOLS = "tools"
    const val PROJECTS = "projects"
    const val SESSIONS = "hub-sessions"
    const val WAITING = "waiting"
    const val SYNC_LINK = "sync-link"
    const val AGENTS = "agents/{serverId}"
    const val AGENT = "agent/{serverId}/{agentId}"
    const val TRACE = "trace/{serverId}/{sessionId}"
    const val WATCH = "watch"

    fun chat(conversationId: String) = "chat/$conversationId"

    fun editServer(serverId: String) = "edit-server/$serverId"

    fun agents(serverId: String) = "agents/$serverId"

    fun agent(
        serverId: String,
        agentId: String,
    ) = "agent/$serverId/${android.net.Uri.encode(agentId)}"

    fun trace(
        serverId: String,
        sessionId: String,
    ) = "trace/$serverId/${android.net.Uri.encode(sessionId)}"
}

private fun restartApp(context: android.content.Context) {
    val intent =
        context.packageManager
            .getLaunchIntentForPackage(context.packageName)
            ?.addFlags(android.content.Intent.FLAG_ACTIVITY_NEW_TASK or android.content.Intent.FLAG_ACTIVITY_CLEAR_TASK)
    if (intent != null) context.startActivity(intent)
    android.os.Process.killProcess(android.os.Process.myPid())
}

@Composable
private fun WhelkApp(
    shares: MutableStateFlow<SharedPayload?>,
    seatLinks: MutableStateFlow<String?>,
    pairLinks: MutableStateFlow<String?>,
    watchLinks: MutableStateFlow<String?>,
    links: MutableStateFlow<WhelkLink?>,
    openConversations: MutableStateFlow<String?> = MutableStateFlow(null),
    openWaiting: MutableStateFlow<Boolean> = MutableStateFlow(false),
) {
    val context = LocalContext.current
    val container = context.whelk
    val navController = rememberNavController()
    val scope = androidx.compose.runtime.rememberCoroutineScope()

    val appearance by container.settings.appearance.collectAsStateWithLifecycle()
    val diffPalette by container.settings.diffPalette.collectAsStateWithLifecycle()
    val defaultSystemPrompt by container.settings.defaultSystemPrompt.collectAsStateWithLifecycle()
    val routing by container.settings.routing.collectAsStateWithLifecycle()
    val hapticsEnabled by container.settings.haptics.collectAsStateWithLifecycle()
    val blockScreenCapture by container.settings.blockScreenCapture.collectAsStateWithLifecycle()
    val routingRules by container.settings.routingRules.collectAsStateWithLifecycle()
    val servers by container.servers.servers().collectAsStateWithLifecycle(emptyList())
    val conversations by container.conversations
        .conversations()
        .collectAsStateWithLifecycle(emptyList())
    val waitingFlow = remember(container) { container.conversations.waiting() }
    val waiting by waitingFlow.collectAsStateWithLifecycle(WaitingList(emptyList(), emptyList()))

    var foregrounds by remember { mutableIntStateOf(0) }
    LifecycleEventEffect(Lifecycle.Event.ON_START) { foregrounds++ }
    val policyHubs = servers.filter { it.kind == ServerKind.WHELK_DAEMON }.map { it.id to it.baseUrl }
    LaunchedEffect(policyHubs, foregrounds) { container.refreshManagedPolicy() }
    val managedPolicy by container.settings.managedPolicy.collectAsStateWithLifecycle()
    val managedLock =
        managedPolicy?.takeIf { it.lockServers }?.let {
            stringResource(R.string.policy_managed_servers, it.setBy.orEmpty())
        }
    val managedNoCloud =
        managedPolicy?.takeIf { !it.allowCloud }?.let {
            stringResource(R.string.policy_managed_no_cloud, it.setBy.orEmpty())
        }

    val resolvingModels = remember { mutableSetOf<String>() }
    val serversNeedingModels =
        servers
            .filter {
                it.kind.isChatBackend &&
                    !it.kind.isOnDevice &&
                    it.defaultModel == null &&
                    it.cachedModels.isEmpty()
            }.map { it.id }
    LaunchedEffect(serversNeedingModels) {
        serversNeedingModels.forEach { serverId ->
            if (!resolvingModels.add(serverId)) return@forEach
            val server =
                servers.firstOrNull { it.id == serverId } ?: run {
                    resolvingModels.remove(serverId)
                    return@forEach
                }
            scope.launch {
                try {
                    runCatching { container.servers.refreshModels(server) }
                    val saved = container.servers.server(serverId)
                    val first = saved?.cachedModels?.firstOrNull()?.id
                    if (saved != null && saved.defaultModel == null && first != null) {
                        container.servers.save(saved.copy(defaultModel = first))
                    }
                } finally {
                    resolvingModels.remove(serverId)
                }
            }
        }
    }

    val systemDark = isSystemInDarkTheme()
    val dark =
        when (appearance) {
            AppearanceChoice.DARK -> true
            AppearanceChoice.PAPER -> false
            AppearanceChoice.SYSTEM -> systemDark
        }

    var availability by remember { mutableStateOf<OnDeviceEngine.Availability?>(null) }
    LaunchedEffect(Unit) { availability = container.onDeviceEngine.availability() }

    var test by remember { mutableStateOf<ConnectionTest>(ConnectionTest.Idle) }

    var shareTarget by remember { mutableStateOf<String?>(null) }
    var shareRefused by remember { mutableIntStateOf(0) }
    var pendingStarter by remember { mutableStateOf<String?>(null) }
    var panes by rememberSaveable(stateSaver = SessionPanesSaver) { mutableStateOf(sessionPanesNew()) }
    var foldSplit by remember { mutableStateOf<Double?>(null) }
    var focusedPane by remember { mutableStateOf<PaneSide?>(null) }
    val conversationModels: ConversationModels = viewModel()

    var startDestination by rememberSaveable { mutableStateOf<String?>(null) }
    LaunchedEffect(Unit) {
        if (startDestination != null) return@LaunchedEffect
        val hasServers = container.servers.all().isNotEmpty()
        val hasConversations =
            container.conversations
                .conversations()
                .first()
                .isNotEmpty()
        startDestination =
            if (hasServers || hasConversations) Routes.LIST else Routes.ADD_SERVER
    }

    val shared by shares.collectAsStateWithLifecycle()
    LaunchedEffect(shared, startDestination) {
        val payload = shared ?: return@LaunchedEffect
        if (startDestination == null) return@LaunchedEffect
        withContext(NonCancellable) {
            val server =
                ModelRouter.automaticRow(
                    container.servers.all().usableChatBackends(container.secrets, container.settings),
                )
            val conversation =
                container.conversations.create(
                    Conversation(
                        title =
                            payload.text
                                .lineSequence()
                                .firstOrNull()
                                ?.take(60)
                                ?.ifBlank { null }
                                ?: payload.attachments.firstOrNull()?.filename
                                ?: "Shared",
                        draft = payload.text.takeIf { it.isNotBlank() },
                    ),
                )
            payload.attachments.takeIf { it.isNotEmpty() }?.let {
                container.attachments.save(conversation.id, DRAFT_MESSAGE_ID, it)
            }
            shareTarget = conversation.id
            shareRefused = payload.refused
        }
        shares.value = null
    }

    var flowCode by remember { mutableStateOf<String?>(null) }
    var flowSeat by remember { mutableStateOf<SeatInvite?>(null) }
    val openConversation by openConversations.collectAsStateWithLifecycle()
    LaunchedEffect(openConversation, startDestination) {
        val id = openConversation ?: return@LaunchedEffect
        if (startDestination == null) return@LaunchedEffect
        openConversations.value = null
        navController.navigate(Routes.chat(id))
    }
    val waitingAsked by openWaiting.collectAsStateWithLifecycle()
    LaunchedEffect(waitingAsked, startDestination) {
        if (!waitingAsked || startDestination == null) return@LaunchedEffect
        openWaiting.value = false
        navController.navigate(Routes.WAITING)
    }
    var settingsSection by remember { mutableStateOf<LinkSettingsSection?>(null) }
    val link by links.collectAsStateWithLifecycle()
    LaunchedEffect(link, startDestination) {
        val opened = link ?: return@LaunchedEffect
        if (startDestination == null) return@LaunchedEffect
        links.value = null
        when (opened) {
            is WhelkLink.NewChat -> {
                if (container.servers.all().none { it.kind.isChatBackend }) {
                    // No model answers yet, so send the person to connect one
                    // rather than drop the New Chat with nothing shown.
                    navController.navigate(Routes.ADD_SERVER_FLOW)
                    return@LaunchedEffect
                }
                val conversation =
                    withContext(NonCancellable) {
                        container.conversations.create(Conversation(title = "New chat", draft = opened.text))
                    }
                openConversations.value = conversation.id
            }
            is WhelkLink.Conversation ->
                if (container.conversations.conversation(opened.id) != null) {
                    openConversations.value = opened.id
                }
            is WhelkLink.Settings -> {
                settingsSection = opened.section
                navController.navigate(Routes.SETTINGS) { launchSingleTop = true }
            }
        }
    }
    val pairLink by pairLinks.collectAsStateWithLifecycle()
    LaunchedEffect(pairLink, startDestination) {
        val raw = pairLink ?: return@LaunchedEffect
        if (startDestination == null) return@LaunchedEffect
        pairLinks.value = null
        flowSeat = null
        flowCode = raw
        navController.navigate(Routes.ADD_SERVER_FLOW)
    }
    var watching by rememberSaveable { mutableStateOf<String?>(null) }
    val watchLink by watchLinks.collectAsStateWithLifecycle()
    LaunchedEffect(watchLink, startDestination) {
        val raw = watchLink ?: return@LaunchedEffect
        if (startDestination == null) return@LaunchedEffect
        watchLinks.value = null
        if (decodeWatchLink(raw) == null) return@LaunchedEffect
        watching = raw
        navController.navigate(Routes.WATCH) { launchSingleTop = true }
    }
    val seatLink by seatLinks.collectAsStateWithLifecycle()
    LaunchedEffect(seatLink, startDestination) {
        val raw = seatLink ?: return@LaunchedEffect
        if (startDestination == null) return@LaunchedEffect
        val invite = decodeSeatInvite(raw)
        seatLinks.value = null
        if (invite == null) return@LaunchedEffect
        flowCode = null
        flowSeat = invite
        navController.navigate(Routes.ADD_SERVER_FLOW)
    }

    val finishFlow: () -> Unit = {
        test = ConnectionTest.Idle
        navController.navigate(Routes.LIST) {
            popUpTo(navController.graph.id) { inclusive = true }
        }
    }
    val flowTest: (ServerConfig, String?) -> Unit = { server, key ->
        test = ConnectionTest.Running
        scope.launch { test = runConnectionTest(container, server, key) }
    }
    val flowSave: (ServerConfig, String?) -> Unit = { server, key ->
        scope.launch {
            if (!managedAllowsSave(container.settings, server)) return@launch
            container.servers.save(server, key)
            WakeReconcileWorker.enqueue(context)
            runCatching { container.servers.refreshModels(server) }
            finishFlow()
        }
    }
    val applyRoster: suspend (PairingCode) -> List<String> = applyRoster@{ code ->
        managedLock?.let { return@applyRoster listOf(it) }
        code.policy?.let { container.settings.teamPolicyJson = encodePolicy(it) }
        val result = container.servers.applyPairingCode(code, presetStore = container.presets)
        val networkLine =
            code.overlay?.let {
                withContext(Dispatchers.IO) { joinOfferedNetwork(container, it) }
            }
        val resources = container.appContext.resources
        buildList {
            add(resources.getQuantityString(R.plurals.pair_added, result.added, result.added))
            if (result.presetsInstalled > 0) {
                add(
                    resources.getQuantityString(
                        R.plurals.pair_presets_installed,
                        result.presetsInstalled,
                        result.presetsInstalled,
                    ),
                )
            }
            if (result.presetsRefused > 0) {
                add(
                    resources.getString(
                        if (result.presetsInstalled == 0) {
                            R.string.pair_presets_need_update
                        } else {
                            R.string.pair_some_presets_need_update
                        },
                    ),
                )
            }
            networkLine?.let { add(it) }
            if (result.unreachable.isNotEmpty()) {
                add(resources.getString(R.string.pair_unreachable, result.unreachable.joinToString(", ")))
            }
            if (result.unsupported.isNotEmpty()) {
                add(resources.getString(R.string.pair_apply_unsupported, result.unsupported.joinToString(", ")))
            }
        }
    }
    val ensureSeatServer: suspend (SeatInvite) -> ServerConfig? = { invite ->
        val existing = container.servers.all().firstOrNull { it.baseUrl == invite.url }
        val server =
            existing?.copy(baseUrl = invite.url, kind = ServerKind.WHELK_DAEMON)
                ?: ServerConfig(
                    name = invite.label?.takeIf { it.isNotBlank() } ?: ServerKind.WHELK_DAEMON.displayName,
                    baseUrl = invite.url,
                    kind = ServerKind.WHELK_DAEMON,
                )
        container.servers.save(server)
        server
    }
    val seatJoin: suspend (ServerConfig, String, String) -> JoinOutcome = { server, code, name ->
        val outcome = container.seatEnrollment.join(server, code, name)
        if (outcome is JoinOutcome.Success) WakeReconcileWorker.enqueue(context)
        outcome
    }

    val agentHubIds = servers.filter { it.kind.isAgentBackend }.map { it.id }
    var wakeState by remember(agentHubIds) { mutableStateOf(readWakeState(context, agentHubIds)) }
    val distributors = remember { UnifiedPush.distributors(context) }
    var chosenDistributor by remember {
        mutableStateOf(UnifiedPush.savedDistributor(context) ?: distributors.firstOrNull())
    }

    LaunchedEffect(Unit) { WakeReconcileWorker.enqueue(context) }

    val notificationPermission =
        rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) {
            wakeState = readWakeState(context, agentHubIds)
        }

    WhelkTheme(dark = dark, diffPalette = diffPalette) {
        container.databaseFailure?.let { failure ->
            DatabaseRecoveryScreen(
                failure = failure,
                onRetry = { restartApp(context) },
                onReset = {
                    WhelkRecord.discard(context)
                    restartApp(context)
                },
            )
            return@WhelkTheme
        }
        val destination = startDestination ?: return@WhelkTheme
        AdaptiveWidth { widthExpanded ->
            val expanded by rememberUpdatedState(widthExpanded)
            LaunchedEffect(panes, widthExpanded) {
                conversationModels.show(sessionPanesShown(panes, roomForTwo = widthExpanded).toSet())
            }
            NavHost(
                navController = navController,
                startDestination = destination,
            ) {
                composable(Routes.LIST) {
                    val exampleStarter = stringResource(R.string.setup_starter)

                    fun open(id: String) {
                        if (expanded) panes = sessionPanesSelect(panes, id) else navController.navigate(Routes.chat(id))
                    }
                    LaunchedEffect(expanded, panes.primary) {
                        if (expanded) return@LaunchedEffect
                        panes.primary?.let {
                            conversationModels.handOff(it)
                            panes = sessionPanesSelect(panes, null)
                            navController.navigate(Routes.chat(it))
                        }
                    }
                    LaunchedEffect(shareTarget) {
                        shareTarget?.let {
                            shareTarget = null
                            open(it)
                        }
                    }
                    var agentStates by remember {
                        mutableStateOf<Map<String, ConversationAgentState>>(emptyMap())
                    }
                    val hubServer = servers.firstOrNull { it.kind == ServerKind.WHELK_DAEMON }
                    val armedKey = conversations.mapNotNull { it.agentSessionId }.sorted()
                    LaunchedEffect(hubServer?.id, armedKey) {
                        val armed = conversations.filter { it.mode == SessionMode.WORK }
                        if (hubServer == null || armed.isEmpty()) {
                            agentStates = emptyMap()
                            return@LaunchedEffect
                        }
                        val adapter =
                            WhelkHubAdapter(
                                context = container.appContext,
                                baseUrl = hubServer.baseUrl,
                                bearerToken = hubBearer(hubServer.id, container.secrets, container.settings),
                                member = container.secrets.apiKey(hubServer.id),
                            )
                        while (isActive) {
                            val summaries = runCatching { adapter.listSessions() }.getOrNull()
                            if (summaries != null) {
                                val bySession = summaries.associateBy { it.sessionId }
                                agentStates =
                                    armed
                                        .mapNotNull { conversation ->
                                            val summary =
                                                bySession[conversation.agentSessionId]
                                                    ?: return@mapNotNull null
                                            conversation.id to
                                                ConversationAgentState(
                                                    running = summary.looping,
                                                    needsApproval = summary.awaitingYou,
                                                )
                                        }.toMap()
                            }
                            delay(5000)
                        }
                    }
                    var away by remember { mutableStateOf<HubAway?>(null) }
                    LaunchedEffect(hubServer?.id) {
                        val server = hubServer ?: return@LaunchedEffect
                        val adapter =
                            WhelkHubAdapter(
                                context = container.appContext,
                                baseUrl = server.baseUrl,
                                bearerToken = hubBearer(server.id, container.secrets, container.settings),
                                member = container.secrets.apiKey(server.id),
                            )
                        val since = container.settings.awayLastSeen.takeIf { it > 0 }
                        val summary = runCatching { adapter.whileAway(since) }.getOrNull()
                        if (summary != null) {
                            away = summary
                            container.settings.markAwaySeen(System.currentTimeMillis())
                        }
                    }
                    ConversationPanes(
                        expanded = expanded,
                        panes = panes,
                        onPanes = { panes = it },
                        onFoldSplit = { foldSplit = it },
                        list = { paneModifier ->
                            ConversationListScreen(
                                modifier = paneModifier,
                                selectedId = panes.primary,
                                onOpenBeside =
                                    if (expanded) {
                                        { panes = sessionPanesOpenBeside(panes, it.id, foldSplit) }
                                    } else {
                                        null
                                    },
                                sidebar = expanded,
                                conversations = conversations,
                                agentStates = agentStates,
                                onOpen = { open(it.id) },
                                onArtifacts = { navController.navigate(Routes.ARTIFACTS) },
                                onTogglePin = { conversation ->
                                    scope.launch {
                                        container.conversations.setPinned(
                                            conversation.id,
                                            !conversation.pinned,
                                        )
                                    }
                                },
                                onRename = { conversation, title ->
                                    scope.launch { container.conversations.setTitle(conversation.id, title) }
                                },
                                onSearch = { container.conversations.search(it) },
                                onDelete = { conversation ->
                                    panes = sessionPanesForget(panes, conversation.id)
                                    scope.launch { container.conversations.delete(conversation.id) }
                                },
                                onNewChat = {
                                    scope.launch {
                                        val conversation =
                                            container.createAutoArmedConversation(title = "New chat")
                                        open(conversation.id)
                                    }
                                },
                                onStartExample = {
                                    scope.launch {
                                        val conversation =
                                            container.createAutoArmedConversation(title = "New chat")
                                        pendingStarter = exampleStarter
                                        open(conversation.id)
                                    }
                                },
                                onSettings = { navController.navigate(Routes.SETTINGS) },
                                onProjects = { navController.navigate(Routes.PROJECTS) },
                                onHubSessions = { navController.navigate(Routes.SESSIONS) },
                                waitingCount =
                                    waiting.items.size.takeIf {
                                        it > 0 || conversations.any { c -> c.mode == SessionMode.WORK }
                                    },
                                onWaiting = { navController.navigate(Routes.WAITING) },
                                onSyncLink = { navController.navigate(Routes.SYNC_LINK) },
                                away = away,
                                onAwayOpen = { link ->
                                    val local = conversations.firstOrNull { it.agentSessionId == link }
                                    if (local != null) {
                                        open(local.id)
                                    } else {
                                        navController.navigate(Routes.SESSIONS)
                                    }
                                },
                            )
                        },
                        detail = { conversationId, side ->
                            val application = context.applicationContext as WhelkApplication
                            val owner = remember(conversationId) { conversationModels.owner(conversationId) }
                            val viewModel: ChatViewModel =
                                viewModel(viewModelStoreOwner = owner, key = conversationId) {
                                    ChatViewModel(application, conversationId)
                                }
                            LaunchedEffect(
                                viewModel,
                            ) { conversationModels.watch(conversationId, viewModel.turnRunning) }
                            ChatScreen(
                                viewModel = viewModel,
                                onBack = null,
                                initialRefused = shareRefused.also { shareRefused = 0 },
                                initialStarter = pendingStarter.also { pendingStarter = null },
                                onOpenConversation = { open(it) },
                                onAddServer = { navController.navigate(Routes.ADD_SERVER) },
                                onOpenSettings = { navController.navigate(Routes.SETTINGS) },
                                pane =
                                    side?.let {
                                        PaneChrome(
                                            side = it,
                                            ownsAccent = sessionPanesAccentOwner(panes, focusedPane, expanded) == it,
                                            focus = { hasFocus ->
                                                if (hasFocus) {
                                                    focusedPane = it
                                                } else if (focusedPane == it) {
                                                    focusedPane = null
                                                }
                                            },
                                            close = {
                                                focusedPane = null
                                                panes = sessionPanesClose(panes, it)
                                            },
                                        )
                                    },
                            )
                        },
                    )
                }

                composable(Routes.CHAT) { entry ->
                    val conversationId = entry.arguments?.getString("conversationId").orEmpty()
                    if (expanded) {
                        LaunchedEffect(conversationId) {
                            panes = sessionPanesSelect(panes, conversationId)
                            conversationModels.show(sessionPanesShown(panes, roomForTwo = true).toSet())
                            navController.navigate(Routes.LIST) {
                                popUpTo(navController.graph.id) { inclusive = true }
                            }
                        }
                        return@composable
                    }
                    viewModel(viewModelStoreOwner = entry, key = "conversation-hold") {
                        ConversationHold(conversationModels, conversationId)
                    }
                    val application = context.applicationContext as WhelkApplication
                    val owner = remember(conversationId) { conversationModels.owner(conversationId) }
                    val viewModel: ChatViewModel =
                        viewModel(viewModelStoreOwner = owner, key = conversationId) {
                            ChatViewModel(application, conversationId)
                        }
                    ChatScreen(
                        viewModel = viewModel,
                        onBack = {
                            if (!navController.popBackStack()) navController.navigate(Routes.LIST)
                        },
                        initialRefused = shareRefused.also { shareRefused = 0 },
                        initialStarter = pendingStarter.also { pendingStarter = null },
                        onOpenConversation = { navController.navigate(Routes.chat(it)) },
                        onAddServer = { navController.navigate(Routes.ADD_SERVER) },
                        onOpenSettings = { navController.navigate(Routes.SETTINGS) },
                    )
                }

                composable(Routes.ADD_SERVER_FLOW) {
                    AddServerFlowScreen(
                        test = test,
                        onTest = flowTest,
                        onSave = flowSave,
                        onResetTest = { test = ConnectionTest.Idle },
                        onApplyRoster = applyRoster,
                        seatInvite = flowSeat,
                        whelkServer = servers.firstOrNull { it.kind == ServerKind.WHELK_DAEMON },
                        ensureSeatServer = ensureSeatServer,
                        onSeatJoin = seatJoin,
                        discover = { discoverLocalServers() },
                        lockedNotice = managedLock,
                        cloudNotice = managedNoCloud,
                        onBack = {
                            flowCode = null
                            flowSeat = null
                            if (!navController.popBackStack()) navController.navigate(Routes.LIST)
                        },
                        onFinished = {
                            flowCode = null
                            flowSeat = null
                            finishFlow()
                        },
                        initialCode = flowCode,
                    )
                }
                composable(Routes.SHARE_SERVERS) {
                    var rosterUrl by remember { mutableStateOf<String?>(null) }
                    var withheld by remember { mutableStateOf<List<String>>(emptyList()) }
                    var includePresets by remember { mutableStateOf(false) }
                    var shareProblem by remember { mutableStateOf<PairingProblem?>(null) }
                    LaunchedEffect(includePresets) {
                        val code =
                            container.servers.rosterCode(
                                if (includePresets) container.presets.sharable() else emptyList(),
                            )
                        rosterUrl = code.url
                        shareProblem = code.problem
                        withheld = container.servers.serversWithheldFromACode().map { it.name }
                    }
                    ShareServersScreen(
                        includePresets = includePresets,
                        onIncludePresetsChange = { includePresets = it },
                        shareProblem = shareProblem,
                        onShare = {
                            rosterUrl?.let { url ->
                                val send =
                                    android.content.Intent(android.content.Intent.ACTION_SEND).apply {
                                        type = "text/plain"
                                        putExtra(android.content.Intent.EXTRA_TEXT, url)
                                    }
                                context.startActivity(
                                    android.content.Intent.createChooser(send, null),
                                )
                            }
                        },
                        withheldFromCode = withheld,
                        onBack = {
                            if (!navController.popBackStack()) navController.navigate(Routes.LIST)
                        },
                    )
                }
                composable(Routes.INVITE_SOMEONE) {
                    val server = servers.firstOrNull { it.kind == ServerKind.WHELK_DAEMON }
                    val leave = { if (!navController.popBackStack()) navController.navigate(Routes.LIST) }
                    if (server == null) {
                        LaunchedEffect(Unit) { leave() }
                    } else {
                        val seatClient = SeatClient(container.secrets)
                        InviteSomeoneScreen(
                            make = {
                                runCatching {
                                    val code = seatClient.invite(server)
                                    SeatInviteMade(code, seatClient.inviteLink(server, code))
                                }
                            },
                            onBack = { leave() },
                        )
                    }
                }
                composable(Routes.APPROVE_PARTNER) {
                    val server = servers.firstOrNull { it.kind == ServerKind.WHELK_DAEMON }
                    val leave = { if (!navController.popBackStack()) navController.navigate(Routes.LIST) }
                    if (server == null) {
                        LaunchedEffect(Unit) { leave() }
                    } else {
                        val seatClient = SeatClient(container.secrets)
                        ApprovePartnerScreen(
                            serverName = server.name,
                            loadModels = { runCatching { seatClient.servedModels(server) } },
                            mint = { partner, models, rate, expires, renewable ->
                                runCatching {
                                    seatClient.mintPartnerGrant(server, partner, models, rate, expires, renewable)
                                }
                            },
                            loadGrants = { runCatching { seatClient.renewablePartnerGrants(server) } },
                            revoke = { id -> runCatching { seatClient.revokePartnerGrant(server, id) } },
                            onBack = { leave() },
                        )
                    }
                }
                composable(Routes.TOOLS) {
                    val server = servers.firstOrNull { it.kind == ServerKind.WHELK_DAEMON }
                    val leave = { if (!navController.popBackStack()) navController.navigate(Routes.LIST) }
                    if (server == null) {
                        LaunchedEffect(Unit) { leave() }
                    } else {
                        val adapter =
                            WhelkHubAdapter(
                                context = container.appContext,
                                baseUrl = server.baseUrl,
                                bearerToken = hubBearer(server.id, container.secrets, container.settings),
                                member = container.secrets.apiKey(server.id),
                            )
                        ToolReviewScreen(
                            load = { runCatching { adapter.toolReview() } },
                            change = { edit ->
                                runCatching {
                                    when (edit) {
                                        is ToolEdit.Enabled -> adapter.setTool(edit.name, edit.on)
                                        is ToolEdit.Describe -> adapter.describeTool(edit.name, edit.text)
                                        is ToolEdit.Rollback -> adapter.rollbackTool(edit.name, edit.version)
                                    }
                                }
                            },
                            onBack = { leave() },
                        )
                    }
                }
                composable(Routes.WAITING) {
                    var answering by remember { mutableStateOf(setOf<String>()) }
                    var failures by remember { mutableStateOf(mapOf<String, String>()) }
                    val noSession = stringResource(R.string.waiting_no_session)
                    val refused = stringResource(app.whelk.core.R.string.agent_answer_failed)
                    WaitingForYouScreen(
                        list = waiting,
                        answering = answering,
                        failures = failures,
                        onAnswer = { item, option ->
                            val key = "${item.conversationId}/${item.requestId}"
                            val conversation = conversations.firstOrNull { it.id == item.conversationId }
                            if (conversation != null && key !in answering) {
                                answering = answering + key
                                failures = failures - key
                                scope.launch {
                                    val answer =
                                        container.answerParkedPermission(conversation, item.requestId, option.id)
                                    answering = answering - key
                                    when (answer) {
                                        PermissionAnswer.SENT -> Unit
                                        PermissionAnswer.NO_SESSION -> failures = failures + (key to noSession)
                                        PermissionAnswer.REFUSED -> failures = failures + (key to refused)
                                    }
                                }
                            }
                        },
                        onOpen = { id ->
                            navController.popBackStack()
                            if (expanded) {
                                panes =
                                    sessionPanesSelect(
                                        panes,
                                        id,
                                    )
                            } else {
                                navController.navigate(Routes.chat(id))
                            }
                        },
                        onBack = { navController.popBackStack() },
                    )
                }
                composable(Routes.SESSIONS) {
                    var phase by remember { mutableStateOf<HubSessionsPhase>(HubSessionsPhase.Loading) }
                    val hub = servers.firstOrNull { it.kind == ServerKind.WHELK_DAEMON }
                    val attachFailed = stringResource(R.string.sessions_attach_failed)
                    val shareFailed = stringResource(R.string.sessions_share_failed)

                    fun adapterFor(server: ServerConfig) =
                        WhelkHubAdapter(
                            context = container.appContext,
                            baseUrl = server.baseUrl,
                            bearerToken = hubBearer(server.id, container.secrets, container.settings),
                            member = container.secrets.apiKey(server.id),
                        )

                    suspend fun load() {
                        phase = HubSessionsPhase.Loading
                        val server = hub
                        if (server == null) {
                            phase = HubSessionsPhase.NoServer
                            return
                        }
                        phase =
                            runCatching { adapterFor(server).listSessionGroups() }
                                .fold(
                                    { HubSessionsPhase.Ready(it) },
                                    { HubSessionsPhase.Unreachable },
                                )
                    }
                    LaunchedEffect(hub?.id) { load() }
                    HubSessionsScreen(
                        phase = phase,
                        onOpenTrace = { summary ->
                            val server = hub ?: return@HubSessionsScreen
                            navController.navigate(Routes.trace(server.id, summary.sessionId))
                        },
                        onAttach = { summary ->
                            val server = hub ?: return@HubSessionsScreen
                            scope.launch {
                                runCatching {
                                    val id = attachHubSession(container.conversations, server, summary)
                                    container.tails.release(id)
                                    container.tails.attach(id)
                                    id
                                }.onSuccess { navController.navigate(Routes.chat(it)) }
                                    .onFailure {
                                        android.widget.Toast
                                            .makeText(context, attachFailed, android.widget.Toast.LENGTH_LONG)
                                            .show()
                                    }
                            }
                        },
                        onRetry = { scope.launch { load() } },
                        onBack = {
                            if (!navController.popBackStack()) navController.navigate(Routes.LIST)
                        },
                        onShare = { summary ->
                            val server = hub ?: return@HubSessionsScreen
                            scope.launch {
                                runCatching { adapterFor(server).share(summary.sessionId) }
                                    .onSuccess { share ->
                                        val link =
                                            encodeWatchLink(
                                                WatchLink(server.baseUrl, share, workspaceName(summary.workspace)),
                                            )
                                        val send =
                                            Intent(Intent.ACTION_SEND)
                                                .setType("text/plain")
                                                .putExtra(Intent.EXTRA_TEXT, link)
                                        context.startActivity(Intent.createChooser(send, null))
                                        load()
                                    }.onFailure {
                                        android.widget.Toast
                                            .makeText(context, shareFailed, android.widget.Toast.LENGTH_LONG)
                                            .show()
                                    }
                            }
                        },
                        onUnshare = { summary ->
                            val server = hub ?: return@HubSessionsScreen
                            scope.launch {
                                runCatching { adapterFor(server).unshare(summary.sessionId) }
                                    .onFailure {
                                        android.widget.Toast
                                            .makeText(context, shareFailed, android.widget.Toast.LENGTH_LONG)
                                            .show()
                                    }
                                load()
                            }
                        },
                    )
                }
                composable(Routes.WATCH) {
                    val link = remember(watching) { watching?.let(::decodeWatchLink) }
                    val leave = { if (!navController.popBackStack()) navController.navigate(Routes.LIST) }
                    if (link == null) {
                        LaunchedEffect(Unit) { leave() }
                    } else {
                        fun watcher(server: ServerConfig) =
                            WhelkHubAdapter(
                                context = container.appContext,
                                baseUrl = server.baseUrl,
                                bearerToken = hubBearer(server.id, container.secrets, container.settings),
                            )
                        WatchScreen(
                            link = link,
                            find = { opened ->
                                findWatchTarget(
                                    opened,
                                    container.servers.all().filter { it.kind == ServerKind.WHELK_DAEMON },
                                ) { server -> watcher(server).watchSummary(opened.share) }
                            },
                            events = { target -> { since -> watcher(target.server).watchEvents(link.share, since) } },
                            onBack = { leave() },
                        )
                    }
                }
                composable(Routes.SYNC_LINK) {
                    SyncLinkScreen(
                        onDone = {
                            if (!navController.popBackStack()) navController.navigate(Routes.LIST)
                        },
                        onBack = {
                            if (!navController.popBackStack()) navController.navigate(Routes.LIST)
                        },
                    )
                }
                composable(Routes.PROJECTS) {
                    var projects by remember { mutableStateOf<List<Project>>(emptyList()) }
                    var files by remember { mutableStateOf<Map<String, List<ProjectFile>>>(emptyMap()) }

                    suspend fun reload() {
                        projects = container.projects.projects()
                        files = projects.associate { it.id to container.projects.files(it.id) }
                    }
                    LaunchedEffect(Unit) { reload() }

                    ProjectsScreen(
                        projects = projects,
                        filesFor = { files[it].orEmpty() },
                        onStart = { project ->
                            scope.launch {
                                val conversation =
                                    container.createAutoArmedConversation(
                                        title = project.name.ifBlank { "New chat" },
                                        projectId = project.id,
                                    )
                                navController.navigate(Routes.chat(conversation.id))
                            }
                        },
                        onSave = {
                            scope.launch {
                                container.projects.save(it)
                                reload()
                            }
                        },
                        onDelete = {
                            scope.launch {
                                container.projects.delete(it.id)
                                reload()
                            }
                        },
                        onAddFile = { project, name, content ->
                            scope.launch {
                                container.projects.addFile(
                                    ProjectFile(projectId = project.id, filename = name, content = content),
                                )
                                reload()
                            }
                        },
                        onRemoveFile = {
                            scope.launch {
                                container.projects.removeFile(it.id)
                                reload()
                            }
                        },
                        onBack = {
                            if (!navController.popBackStack()) navController.navigate(Routes.LIST)
                        },
                        loadBoard = { container.conversations.board(it) },
                        editBoard = { card, item, value ->
                            container.conversations.append(
                                card.conversationId,
                                listOf(SessionEvent.Edited(CardEdit(card.cardId, item, value))),
                            )
                        },
                    )
                }

                composable(Routes.ARTIFACTS) {
                    var artifacts by remember { mutableStateOf<List<ArtifactEntry>>(emptyList()) }
                    var documents by remember { mutableStateOf<List<DocumentArtifact>>(emptyList()) }
                    LaunchedEffect(Unit) {
                        artifacts = container.conversations.artifacts()
                        documents = container.conversations.documents()
                    }

                    ArtifactGalleryScreen(
                        artifacts = artifacts,
                        documents = documents,
                        conversationTitles = conversations.associate { it.id to it.title },
                        onBack = { navController.popBackStack() },
                        onOpenConversation = { navController.navigate(Routes.chat(it)) },
                    )
                }

                composable(Routes.USAGE) {
                    var metrics by remember { mutableStateOf<List<ModelMetrics>?>(emptyList()) }
                    LaunchedEffect(Unit) { metrics = container.conversations.usageMetrics() }
                    var spend by remember { mutableStateOf<List<HubSpend>>(emptyList()) }
                    LaunchedEffect(Unit) { spend = hubSpend(context, container) }

                    UsageScreen(
                        metrics = metrics,
                        onBack = { navController.popBackStack() },
                        hubSpend = spend,
                    )
                }

                composable(Routes.LICENSES) {
                    LicensesScreen(onBack = { navController.popBackStack() })
                }

                composable(Routes.SETTINGS) {
                    LifecycleEventEffect(Lifecycle.Event.ON_RESUME) {
                        wakeState = readWakeState(context, agentHubIds)
                    }
                    val policy by container.settings.policy.collectAsStateWithLifecycle()
                    var imageServer by remember { mutableStateOf(container.settings.imageServerUrl) }
                    var imageDialect by remember {
                        mutableStateOf(ImageDialect.fromWire(container.settings.imageDialect))
                    }
                    var imageModel by remember { mutableStateOf(container.settings.imageModel) }
                    var presets by remember { mutableStateOf<List<Preset>>(emptyList()) }
                    val presetImported = stringResource(R.string.presets_imported)
                    val presetImportFailed = stringResource(R.string.presets_import_failed)
                    val presetImportOutdated = stringResource(R.string.presets_import_outdated)

                    suspend fun reloadPresets() {
                        presets = container.presets.presets()
                    }
                    LaunchedEffect(Unit) { reloadPresets() }
                    val presetImportLauncher =
                        rememberLauncherForActivityResult(
                            androidx.activity.result.contract.ActivityResultContracts
                                .GetContent(),
                        ) { uri ->
                            uri ?: return@rememberLauncherForActivityResult
                            scope.launch {
                                val text =
                                    runCatching {
                                        context.contentResolver
                                            .openInputStream(uri)
                                            ?.bufferedReader()
                                            ?.use { it.readText() }
                                    }.getOrNull()
                                val result =
                                    text?.let {
                                        container.presets.import(it, PresetOrigin.URL)
                                    }
                                android.widget.Toast
                                    .makeText(
                                        context,
                                        when {
                                            result?.preset != null -> presetImported
                                            result?.problem is PresetProblem.UnsupportedVersion ->
                                                presetImportOutdated

                                            else -> presetImportFailed
                                        },
                                        android.widget.Toast.LENGTH_LONG,
                                    ).show()
                                reloadPresets()
                            }
                        }
                    SettingsScreen(
                        servers = servers,
                        appearance = appearance,
                        routing = routing,
                        onDeviceAvailability = availability,
                        onDeviceName = container.onDeviceEngine.displayName,
                        onDeviceInRoster = servers.any { it.kind.isOnDevice },
                        onAddOnDevice = { scope.launch { container.addOnDeviceModel() } },
                        onAppearanceChange = container.settings::setAppearance,
                        defaultSystemPrompt = defaultSystemPrompt,
                        onDefaultSystemPromptChange = container.settings::setDefaultSystemPrompt,
                        onRoutingChange = container.settings::setRouting,
                        onOpenUsage = { navController.navigate(Routes.USAGE) },
                        onOpenLicenses = { navController.navigate(Routes.LICENSES) },
                        onAddServer = {
                            flowCode = null
                            flowSeat = null
                            navController.navigate(Routes.ADD_SERVER_FLOW)
                        },
                        onDeleteServer = { server ->
                            if (serverListOpen(managedPolicy)) scope.launch { container.servers.delete(server.id) }
                        },
                        canEditServers = !policy.lockServers,
                        serverUsage = { container.conversations.usage(it.id) },
                        secrets = container.secrets,
                        settings = container.settings,
                        haptics = hapticsEnabled,
                        onHapticsChange = { container.settings.setHaptics(it) },
                        blockScreenCapture = blockScreenCapture,
                        onBlockScreenCaptureChange = { container.settings.setBlockScreenCapture(it) },
                        routingRules = routingRules,
                        onRoutingRulesChange = { container.settings.setRoutingRules(it) },
                        onShareServers = { navController.navigate(Routes.SHARE_SERVERS) },
                        onJoinTeam = {
                            flowCode = null
                            flowSeat = null
                            navController.navigate(Routes.ADD_SERVER_FLOW)
                        },
                        onApprovePartner = { navController.navigate(Routes.APPROVE_PARTNER) },
                        onInviteSomeone = { navController.navigate(Routes.INVITE_SOMEONE) },
                        onReviewTools = { navController.navigate(Routes.TOOLS) },
                        onManageAgents = { navController.navigate(Routes.agents(it)) },
                        canApprovePartner = servers.any { it.kind == ServerKind.WHELK_DAEMON },
                        onLinkDevice = { navController.navigate(Routes.SYNC_LINK) },
                        section = settingsSection,
                        onSectionShown = { settingsSection = null },
                        imageServer = imageServer,
                        imageDialect = imageDialect,
                        imageModel = imageModel,
                        onImageServerChange = {
                            imageServer = it
                            container.settings.imageServerUrl = it
                        },
                        onImageDialectChange = {
                            imageDialect = it
                            container.settings.imageDialect = it.wire
                        },
                        onImageModelChange = {
                            imageModel = it
                            container.settings.imageModel = it
                        },
                        wakeState = wakeState,
                        distributors = distributors,
                        chosenDistributor = chosenDistributor,
                        onChooseDistributor = { chosenDistributor = it },
                        distributorLabel = { pkg -> distributorLabel(context, pkg) },
                        onEditServer = { navController.navigate(Routes.editServer(it.id)) },
                        onWakeToggle = { on ->
                            if (on) {
                                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                                    notificationPermission.launch(
                                        android.Manifest.permission.POST_NOTIFICATIONS,
                                    )
                                }
                                (chosenDistributor ?: distributors.firstOrNull())?.let {
                                    UnifiedPush.register(context, it)
                                }
                            } else {
                                UnifiedPush.endpoint(context)?.let {
                                    WakeRegistration.unregisterFromHubs(context, it)
                                    WakeReconcileWorker.cancel(context)
                                }
                                UnifiedPush.unregister(context)
                            }
                            wakeState = readWakeState(context, agentHubIds)
                        },
                        onBack = { navController.popBackStack() },
                        presets = presets,
                        knownModels =
                            servers
                                .flatMap { server -> server.cachedModels.map { it.id } }
                                .distinct(),
                        onStartPreset = { preset ->
                            scope.launch {
                                val conversation =
                                    container.conversations.create(
                                        Conversation(
                                            title = preset.name.ifBlank { "New chat" },
                                            serverId = preset.serverId,
                                            modelId = preset.modelId,
                                            systemPrompt = preset.systemPrompt.ifBlank { null },
                                            presetConnectorIds = preset.connectorIds,
                                        ),
                                    )
                                navController.navigate(Routes.chat(conversation.id))
                            }
                        },
                        onSavePreset = {
                            scope.launch {
                                container.presets.save(it)
                                reloadPresets()
                            }
                        },
                        onDeletePreset = {
                            scope.launch {
                                container.presets.delete(it.id)
                                reloadPresets()
                            }
                        },
                        onSharePreset = { preset ->
                            scope.launch {
                                val text = container.presets.exportText(preset)
                                val send =
                                    android.content.Intent(android.content.Intent.ACTION_SEND).apply {
                                        type = "application/json"
                                        putExtra(android.content.Intent.EXTRA_TEXT, text)
                                    }
                                context.startActivity(
                                    android.content.Intent.createChooser(send, null),
                                )
                            }
                        },
                        onImportPreset = { presetImportLauncher.launch("*/*") },
                    )
                }

                composable(Routes.ADD_SERVER) {
                    var setupFailure by remember { mutableStateOf<String?>(null) }
                    val setupNotSaved = stringResource(R.string.setup_not_saved)
                    val setupStarter = stringResource(R.string.setup_starter)
                    val setupDone by container.settings.completedSetupFlow.collectAsStateWithLifecycle()
                    val firstRun = servers.isEmpty() && conversations.isEmpty()
                    if (firstRun && !setupDone) {
                        val applySetup: (SetupState) -> Unit = { state ->
                            scope.launch {
                                try {
                                    if (state.hub == SetupHub.ON_DEVICE) {
                                        container.addOnDeviceModel()
                                    }
                                    val appContext = container.appContext
                                    SetupApply.rows(state) { appContext.getString(it) }.forEach { planned ->
                                        container.servers.save(planned.row, apiKey = planned.apiKey)
                                        runCatching { container.servers.refreshModels(planned.row) }
                                        if (planned.wantsWake) WakeReconcileWorker.enqueue(appContext)
                                    }
                                    container.settings.setAutomaticRouting(state.automaticRouting)
                                    state.approvals?.let { container.settings.setApprovals(it.core) }
                                    val landed =
                                        runCatching {
                                            val held = container.conversations.all().size
                                            if (landsInAConversation(
                                                    configured = state.writtenServers.isNotEmpty(),
                                                    conversationCount = held.toUInt(),
                                                )
                                            ) {
                                                val created =
                                                    container.createAutoArmedConversation(title = "New chat")
                                                pendingStarter = setupStarter
                                                created.id
                                            } else {
                                                null
                                            }
                                        }.getOrNull()
                                    setupFailure = null
                                    container.settings.setCompletedSetupFlow(true)
                                    navController.navigate(
                                        landed?.let { Routes.chat(it) } ?: Routes.LIST,
                                    ) {
                                        popUpTo(Routes.ADD_SERVER) { inclusive = true }
                                    }
                                } catch (failure: Exception) {
                                    setupFailure =
                                        setupNotSaved.format(
                                            failure.localizedMessage ?: failure.toString(),
                                        )
                                }
                            }
                        }
                        SetupScreen(
                            onDevice = availability.setupPresence { availability.describe() },
                            onPair = {
                                flowCode = null
                                flowSeat = null
                                navController.navigate(Routes.ADD_SERVER_FLOW)
                            },
                            failure = setupFailure,
                            onFinished = applySetup,
                            onAddAgent = { url -> applySetup(SetupState(agentAddress = url)) },
                        )
                    } else {
                        AddServerFlowScreen(
                            test = test,
                            onTest = flowTest,
                            onSave = flowSave,
                            onResetTest = { test = ConnectionTest.Idle },
                            onApplyRoster = applyRoster,
                            seatInvite = null,
                            whelkServer = servers.firstOrNull { it.kind == ServerKind.WHELK_DAEMON },
                            ensureSeatServer = ensureSeatServer,
                            onSeatJoin = seatJoin,
                            discover = { discoverLocalServers() },
                            lockedNotice = managedLock,
                            cloudNotice = managedNoCloud,
                            onBack = {
                                if (!navController.popBackStack()) navController.navigate(Routes.LIST)
                            },
                            onFinished = finishFlow,
                            initialCode = null,
                        )
                    }
                }

                composable(Routes.EDIT_SERVER) { entry ->
                    val serverId = entry.arguments?.getString("serverId").orEmpty()
                    val existing = servers.firstOrNull { it.id == serverId }
                    if (existing == null) {
                        LaunchedEffect(serverId) { navController.popBackStack() }
                    } else {
                        AddServerScreen(
                            test = test,
                            onTest = { server, key ->
                                test = ConnectionTest.Running
                                scope.launch {
                                    test = runConnectionTest(container, server, key)
                                }
                            },
                            onSave = { server, key ->
                                scope.launch {
                                    if (!managedAllowsSave(container.settings, server)) return@launch
                                    container.servers.save(server, key)
                                    if (server.kind == ServerKind.WHELK_DAEMON) WakeReconcileWorker.enqueue(context)
                                    runCatching { container.servers.refreshModels(server) }
                                    test = ConnectionTest.Idle
                                    navController.popBackStack()
                                }
                            },
                            onBack = {
                                test = ConnectionTest.Idle
                                navController.popBackStack()
                            },
                            existing = existing,
                            cloudNotice = managedNoCloud,
                        )
                    }
                }

                composable(Routes.AGENTS) { entry ->
                    val serverId = entry.arguments?.getString("serverId").orEmpty()
                    val server = servers.firstOrNull { it.id == serverId }
                    val leave = { if (!navController.popBackStack()) navController.navigate(Routes.LIST) }
                    if (server == null) {
                        LaunchedEffect(serverId) { leave() }
                    } else {
                        AgentListScreen(
                            baseUrl = server.baseUrl,
                            serverId = server.id,
                            secrets = container.secrets,
                            onOpenAgent = { navController.navigate(Routes.agent(serverId, it)) },
                            onBack = { leave() },
                        )
                    }
                }

                composable(Routes.AGENT) { entry ->
                    val serverId = entry.arguments?.getString("serverId").orEmpty()
                    val agentId = entry.arguments?.getString("agentId").orEmpty()
                    val server = servers.firstOrNull { it.id == serverId }
                    val leave = { if (!navController.popBackStack()) navController.navigate(Routes.LIST) }
                    if (server == null) {
                        LaunchedEffect(serverId) { leave() }
                    } else {
                        AgentDetailsScreen(
                            baseUrl = server.baseUrl,
                            serverId = server.id,
                            agentId = agentId,
                            secrets = container.secrets,
                            onBack = { leave() },
                        )
                    }
                }

                composable(Routes.TRACE) { entry ->
                    val serverId = entry.arguments?.getString("serverId").orEmpty()
                    val sessionId = entry.arguments?.getString("sessionId").orEmpty()
                    val server = servers.firstOrNull { it.id == serverId }
                    val leave = { if (!navController.popBackStack()) navController.navigate(Routes.LIST) }
                    if (server == null) {
                        LaunchedEffect(serverId) { leave() }
                    } else {
                        TraceScreen(
                            baseUrl = server.baseUrl,
                            serverId = server.id,
                            sessionId = sessionId,
                            secrets = container.secrets,
                            onBack = { leave() },
                        )
                    }
                }
            }
        }
    }
}

private suspend fun runConnectionTest(
    container: AppContainer,
    server: ServerConfig,
    apiKey: String?,
): ConnectionTest =
    try {
        if (server.kind == ServerKind.WHELK_DAEMON) {
            val hub =
                WhelkHubAdapter(
                    context = container.appContext,
                    baseUrl = server.baseUrl,
                    bearerToken = apiKey,
                )
            val handshake = hub.handshake()
            hub.requireCompatible(handshake)
            return ConnectionTest.Reachable(emptyList())
        }
        val probe =
            when (server.kind) {
                ServerKind.ANTHROPIC ->
                    AnthropicCompatAdapter(
                        context = container.appContext,
                        baseUrl = server.baseUrl,
                        apiKey = apiKey,
                    )

                else ->
                    OpenAICompatAdapter(
                        context = container.appContext,
                        baseUrl = server.baseUrl,
                        apiKey = apiKey,
                        dialect = server.dialect,
                    )
            }
        ConnectionTest.Reachable(probe.models().map { it.id })
    } catch (failure: AdapterException) {
        ConnectionTest.Failed(
            failure.error.sessionError(container.appContext, null).displayMessage(container.appContext.resources),
        )
    } catch (failure: Throwable) {
        ConnectionTest.Failed("Can't reach that address. Is the server running?")
    }

/** The app's own name for a distributor package, or the package when it has none. */
private fun distributorLabel(
    context: android.content.Context,
    packageName: String,
): String =
    runCatching {
        val manager = context.packageManager
        manager.getApplicationLabel(manager.getApplicationInfo(packageName, 0)).toString()
    }.getOrDefault(packageName)

private fun readWakeState(
    context: android.content.Context,
    hubIds: List<String>,
): WakeState {
    // With no Whelk Server row there is nowhere to send an endpoint, and
    // "every hub confirmed" over an empty list would otherwise read On.
    if (hubIds.isEmpty()) return WakeState.NoServer
    // Read once. The endpoint lives in SharedPreferences that register and
    // unregister rewrite, so three reads ending in `!!` could see it cleared
    // between the check and the use (RD-836).
    val endpoint = UnifiedPush.endpoint(context)
    return when {
        endpoint != null && !WakeRegistration.everyHubConfirmed(context, hubIds) ->
            WakeState.Unconfirmed
        UnifiedPush.distributors(context).isEmpty() -> WakeState.NoDistributor
        endpoint != null ->
            WakeState.On(
                endpoint = endpoint,
                notificationsAllowed =
                    context
                        .getSystemService(android.app.NotificationManager::class.java)
                        ?.areNotificationsEnabled() ?: false,
            )
        UnifiedPush.savedDistributor(context) != null -> WakeState.Pending
        else -> WakeState.Off
    }
}

private suspend fun joinOfferedNetwork(
    container: AppContainer,
    invite: OverlayInvite,
): String {
    val context = container.appContext
    val server =
        container.servers
            .all()
            .firstOrNull { it.kind == ServerKind.WHELK_DAEMON }
            ?: return context.getString(app.whelk.core.R.string.net_no_server)
    if (!OverlayConsent.isGranted(context)) {
        return context.getString(app.whelk.core.R.string.net_consent_from_settings)
    }
    val token = container.secrets.apiKey(server.id)
    val privateKey = container.overlay.privateKey()
    val publicKey =
        runCatching { overlayPublicKeyFor(privateKey) }.getOrNull()
            ?: return context.getString(app.whelk.core.R.string.net_key_unreadable)
    return OverlayEnrollment
        .enroll(server.baseUrl, token, container.overlay.deviceId(), publicKey)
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
                OverlayTunnel(context)
                    .bringUp(config)
                    .fold(
                        onSuccess = {
                            container.overlay.remember(enrollment.address)
                            container.overlay.keepInvite(invite)
                            context.getString(
                                app.whelk.core.R.string.net_joined,
                                enrollment.address,
                                enrollment.serverEndpoint,
                            )
                        },
                        onFailure = {
                            OverlayEnrollment.leave(
                                server.baseUrl,
                                token,
                                container.overlay.deviceId(),
                            )
                            context.getString(app.whelk.core.R.string.net_tunnel_refused)
                        },
                    )
            },
            onFailure = { it.overlayProblem().userMessage(context) },
        )
}
