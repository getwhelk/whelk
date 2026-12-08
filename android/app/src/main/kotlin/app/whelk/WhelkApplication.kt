package app.whelk

import android.app.Application
import android.content.Context
import app.whelk.agent.ArmedSessionTails
import app.whelk.core.adapter.AdapterError
import app.whelk.core.adapter.AdapterException
import app.whelk.core.adapter.SeatClient
import app.whelk.core.adapter.WhelkHubAdapter
import app.whelk.core.adapter.startingRungFor
import app.whelk.core.event.AgentBoundary
import app.whelk.core.event.SessionEvent
import app.whelk.core.ondevice.OnDeviceEngine
import app.whelk.core.policy.adoptManagedPolicy
import app.whelk.core.policy.pruneForRetention
import app.whelk.core.storage.AttachmentStore
import app.whelk.core.storage.ContextRecordStrings
import app.whelk.core.storage.Conversation
import app.whelk.core.storage.ConversationStore
import app.whelk.core.storage.DeviceKey
import app.whelk.core.storage.KeystoreSecretStore
import app.whelk.core.storage.MentionGrantStore
import app.whelk.core.storage.PresetStore
import app.whelk.core.storage.ProjectStore
import app.whelk.core.storage.RecordOpenFailure
import app.whelk.core.storage.SecretStore
import app.whelk.core.storage.ServerConfig
import app.whelk.core.storage.ServerKind
import app.whelk.core.storage.ServerStore
import app.whelk.core.storage.WhelkRecord
import app.whelk.core.sync.FieldSync
import app.whelk.core.trace.SpeedTrace
import app.whelk.net.OverlayKeys
import app.whelk.ondevice.OnDeviceEngineFactory
import app.whelk.seat.SeatEnrollment
import app.whelk.settings.WhelkSettings
import app.whelk.sync.PrefsSyncMarkers
import app.whelk.sync.SyncScheduler
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import uniffi.whelk_core.PinnedFile
import uniffi.whelk_core.PresetConnectorCandidate
import uniffi.whelk_core.SystemPromptParts
import uniffi.whelk_core.bearerForServer
import uniffi.whelk_core.composeSystemPrompt
import uniffi.whelk_core.devicePublicKey
import uniffi.whelk_core.policyAllowsConnector
import uniffi.whelk_core.policyCapsRung
import uniffi.whelk_core.presetConnectorsToEnable
import kotlin.concurrent.thread

class AppContainer(
    context: Context,
    val settings: WhelkSettings,
) {
    val appContext: Context = context.applicationContext

    var databaseFailure: DatabaseFailure? = null
        private set

    data class DatabaseFailure(
        val path: String,
        val reason: RecordOpenFailure.Reason,
        val underlying: String,
    ) {
        val offersNewRecord: Boolean get() = reason == RecordOpenFailure.Reason.KEY_REJECTED
    }

    val record: WhelkRecord = openRecord()

    private fun openRecord(): WhelkRecord =
        try {
            SpeedTrace.section(SpeedTrace.OPEN_RECORD) { WhelkRecord.open(appContext) }
        } catch (failure: Exception) {
            databaseFailure =
                DatabaseFailure(
                    path = WhelkRecord.file(appContext).path,
                    reason = (failure as? RecordOpenFailure)?.reason ?: RecordOpenFailure.Reason.FAILED,
                    underlying = failure.toString(),
                )
            WhelkRecord.inMemory()
        }

    val secrets: SecretStore = KeystoreSecretStore(appContext)
    val conversations: ConversationStore = ConversationStore(record, ContextRecordStrings(appContext))
    val presets: PresetStore = PresetStore(record)
    val projects: ProjectStore = ProjectStore(record)
    val attachments: AttachmentStore = AttachmentStore(record)

    val mentionGrants: MentionGrantStore = MentionGrantStore(record)

    val onDeviceEngine: OnDeviceEngine = OnDeviceEngineFactory.create(appContext)

    val servers: ServerStore = ServerStore(appContext, record, secrets, onDeviceEngine)

    val overlay: OverlayKeys = OverlayKeys(secrets)

    val seatEnrollment: SeatEnrollment = SeatEnrollment(SeatClient(secrets), secrets, settings)

    val fieldSync: FieldSync = FieldSync(presets, settings, PrefsSyncMarkers(appContext), conversations)

    private val fieldScope = CoroutineScope(SupervisorJob() + Dispatchers.IO)

    private val syncDevice: String? by lazy {
        DeviceKey.loadOrCreate(appContext)?.let { devicePublicKey(it) }
    }

    val sync: SyncScheduler =
        SyncScheduler(
            appContext = appContext,
            servers = servers,
            conversations = conversations,
            fieldSync = fieldSync,
            secrets = secrets,
            syncEnabled = settings.syncEnabled,
        )

    init {
        val noteSyncedFields = {
            fieldScope.launch { syncDevice?.let { fieldSync.note(it) } }
            sync.poke()
            Unit
        }
        presets.onChange = noteSyncedFields
        settings.onSyncedChange = noteSyncedFields
        conversations.onLocalWrite = { sync.poke() }
        noteSyncedFields()
        sync.start()
    }

    private val onDeviceRow = Mutex()

    suspend fun addOnDeviceModel(): ServerConfig =
        onDeviceRow.withLock {
            servers.all().firstOrNull { it.kind.isOnDevice }?.let { return@withLock it }
            val config =
                ServerConfig(
                    name = onDeviceEngine.displayName,
                    baseUrl = ON_DEVICE_SENTINEL_URL,
                    kind = ServerKind.ON_DEVICE,
                    defaultModel = onDeviceEngine.modelId,
                )
            servers.save(config)
            config
        }

    private val policyRefresh = Mutex()

    suspend fun refreshManagedPolicy() =
        policyRefresh.withLock {
            val nowMillis = System.currentTimeMillis()
            val hubs =
                servers.all().filter { it.kind == ServerKind.WHELK_DAEMON }.map {
                    WhelkHubAdapter(appContext, it.baseUrl, hubBearer(it.id, secrets, settings), secrets.apiKey(it.id))
                }
            settings.managedPolicyEnvelope = adoptManagedPolicy(settings.managedPolicyEnvelope, hubs, nowMillis / 1000)
            pruneForRetention(settings.policy.value, conversations, nowMillis)
        }

    val drainer =
        app.whelk.ui.chat
            .FollowUpDrainer(appContext as Application, conversations)

    val tails: ArmedSessionTails =
        ArmedSessionTails(
            appContext = appContext,
            conversations = conversations,
            servers = servers,
            secrets = secrets,
            settings = settings,
            scope = CoroutineScope(SupervisorJob() + Dispatchers.IO),
        )

    // / What a manual arm does after the session exists: turn on the preset's
    // / badged connectors the catalog offers, and say nothing about the rest.
    private suspend fun applyPresetConnectors(
        adapter: WhelkHubAdapter,
        sessionId: String,
        wanted: List<String>,
    ) {
        if (wanted.isEmpty()) return
        val catalog = runCatching { adapter.connectors(sessionId) }.getOrNull() ?: return
        val turnOn =
            presetConnectorsToEnable(
                wanted.filter { policyAllowsConnector(settings.policy.value, it) },
                catalog.map { PresetConnectorCandidate(id = it.id, badged = it.badged, enabled = it.enabled) },
            )
        for (id in turnOn) {
            runCatching { adapter.setConnector(sessionId, id, true) }
        }
    }

    suspend fun createAutoArmedConversation(
        title: String,
        projectId: String? = null,
        presetConnectorIds: List<String> = emptyList(),
    ): Conversation {
        val server = armableAgentServer(servers.all())
        // Opening a chat never waits on the server. Create the chat now; when a
        // Whelk Server can host an agent, arm it in the background and attach
        // the session in place. A slow or refusing arm leaves a working plain
        // chat, so New Chat is always immediate.
        val conversation =
            conversations.create(
                Conversation(
                    title = title,
                    projectId = projectId,
                    serverId = server?.id,
                    presetConnectorIds = presetConnectorIds,
                ),
            )
        if (server != null) {
            fieldScope.launch {
                armConversationInBackground(conversation.id, server, projectId, presetConnectorIds)
            }
        }
        return conversation
    }

    // Arm an open chat in the background. fieldScope owns the work, so it never
    // blocks the chat from opening and it outlives the screen. On success the
    // session attaches to the chat in place; a refusal the server explains is
    // shown once on the chat; an unreachable server stays quiet, because a
    // sleeping machine is not an error.
    private suspend fun armConversationInBackground(
        conversationId: String,
        server: ServerConfig,
        projectId: String?,
        presetConnectorIds: List<String>,
    ) {
        val workspace = server.workspace!!.trim()
        // The row's chosen default, or the server's own general route; the first
        // listed model is never a silent choice for an agent.
        val model =
            server.defaultModel
                ?: server.cachedModels.firstOrNull { it.id == "whelk/general" }?.id
                ?: ""
        val adapter =
            WhelkHubAdapter(
                appContext,
                server.baseUrl,
                hubBearer(server.id, secrets, settings),
                secrets.apiKey(server.id),
            )
        // The same prompt a manual arm sends: the app's default, and the
        // project's own prompt and pinned files when the conversation has one.
        val project = projectId?.let { projects.project(it) }
        val files = if (project == null) emptyList() else projects.files(project.id)
        val systemPrompt =
            composeSystemPrompt(
                SystemPromptParts(
                    conversation = null,
                    appDefault = settings.defaultSystemPrompt.value,
                    project = project?.systemPrompt,
                    files = files.map { PinnedFile(it.filename, it.content) },
                ),
            )
        val sessionId =
            try {
                adapter.createSession(
                    workspace,
                    "",
                    model,
                    systemPrompt,
                    policy = policyCapsRung(settings.policy.value, startingRungFor(settings.approvals.value)),
                )
            } catch (failure: AdapterException) {
                if (failure.error is AdapterError.Http) {
                    // The sentence is the wire module's own for this error, so
                    // every client reads the record the same way.
                    runCatching {
                        conversations.append(
                            conversationId,
                            listOf(SessionEvent.Failure(failure.error.sessionError(appContext, null))),
                        )
                    }
                }
                return
            } catch (_: Throwable) {
                return
            }
        runCatching {
            conversations.append(
                conversationId,
                listOf(
                    SessionEvent.Boundary(
                        AgentBoundary(
                            armed = true,
                            harness = server.kind.wire,
                            host = server.baseUrl,
                            workspace = workspace,
                            sessionId = sessionId,
                            seededFromTranscript = false,
                        ),
                    ),
                ),
            )
            // The row the agent thinks on, so the header can say Cloud when the
            // route it took leaves the device.
            conversations.conversation(conversationId)?.let { current ->
                conversations.update(
                    current.copy(
                        serverId = server.id,
                        modelId = model.ifBlank { null },
                        agentSessionId = sessionId,
                        agentHarness = server.kind.wire,
                        agentHost = server.baseUrl,
                        agentWorkspace = workspace,
                    ),
                )
            }
            tails.attach(conversationId)
            applyPresetConnectors(adapter, sessionId, presetConnectorIds)
        }
    }
}

internal fun armableAgentServer(servers: List<ServerConfig>): ServerConfig? =
    servers.firstOrNull { it.kind == ServerKind.WHELK_DAEMON && !it.workspace.isNullOrBlank() }

class WhelkApplication : Application() {
    lateinit var settings: WhelkSettings
        private set

    private val opening = CompletableDeferred<AppContainer>()

    @Volatile
    private var opened: AppContainer? = null

    val container: AppContainer
        get() = opened ?: runBlocking { opening.await() }

    suspend fun awaitContainer(): AppContainer = opening.await()

    override fun onCreate() {
        super.onCreate()
        settings = WhelkSettings(this)
        thread(name = "whelk-open-record") { openRecord() }
    }

    private fun openRecord() {
        val container =
            try {
                AppContainer(this, settings)
            } catch (failure: Throwable) {
                opening.completeExceptionally(failure)
                throw failure
            }
        opened = container
        opening.complete(container)
        if (container.databaseFailure != null) return
        CoroutineScope(SupervisorJob() + Dispatchers.IO).launch {
            container.conversations.repairInterruptedConversations(
                cutOffMessage = getString(app.whelk.core.R.string.repair_cut_off),
                noReplyMessage = getString(app.whelk.core.R.string.repair_no_reply),
            )
            container.tails.attachAll()
            container.drainer.drainAll()
            container.seatEnrollment.renewOnStart(container.servers.all())
        }
    }
}

val Context.whelk: AppContainer
    get() = (applicationContext as WhelkApplication).container

fun hubBearer(
    serverId: String,
    secrets: SecretStore,
    settings: WhelkSettings,
): String? =
    bearerForServer(
        serverId,
        secrets.apiKey(serverId),
        settings.seatServerId,
        secrets.seatLeaseToken(),
    )

// A chat server this device can actually use: an on-device model, or a server
// that holds a credential (an API key, or a seat lease for a hub). A tokenless
// hub left by a failed seat pairing is never selected, so it is not a dead end.
fun ServerConfig.hasChatCredential(
    secrets: SecretStore,
    settings: WhelkSettings,
): Boolean =
    when (kind) {
        ServerKind.ON_DEVICE -> true
        ServerKind.WHELK_DAEMON -> hasApiKey || hubBearer(id, secrets, settings) != null
        ServerKind.OPENAI_COMPAT, ServerKind.ANTHROPIC -> true
        ServerKind.OPENCODE, ServerKind.ACP_DSH -> false
    }

fun List<ServerConfig>.usableChatBackends(
    secrets: SecretStore,
    settings: WhelkSettings,
): List<ServerConfig> = filter { it.kind.isChatBackend && it.hasChatCredential(secrets, settings) }
