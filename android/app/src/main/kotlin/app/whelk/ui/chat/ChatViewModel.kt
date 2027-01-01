package app.whelk.ui.chat

import android.app.Application
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.util.Base64
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import app.whelk.R
import app.whelk.agent.TailWait
import app.whelk.agent.answerParkedPermission
import app.whelk.agent.attachChildSession
import app.whelk.core.LogDecodeException
import app.whelk.core.adapter.AdapterError
import app.whelk.core.adapter.AdapterException
import app.whelk.core.adapter.AgentUnreachableClassifier
import app.whelk.core.adapter.ChatMessage
import app.whelk.core.adapter.ChatRequest
import app.whelk.core.adapter.DocumentIngest
import app.whelk.core.adapter.MessageAttachment
import app.whelk.core.adapter.TransportStatus
import app.whelk.core.adapter.UpstreamAnswer
import app.whelk.core.adapter.WhelkHubAdapter
import app.whelk.core.adapter.startingRungFor
import app.whelk.core.event.AgentBoundary
import app.whelk.core.event.Channel
import app.whelk.core.event.ChildSessionView
import app.whelk.core.event.ContextSnapshot
import app.whelk.core.event.ErrorCode
import app.whelk.core.event.ErrorReason
import app.whelk.core.event.MessageDelta
import app.whelk.core.event.MessageEnd
import app.whelk.core.event.MessageStart
import app.whelk.core.event.PermissionOption
import app.whelk.core.event.PromptDequeued
import app.whelk.core.event.PromptQueued
import app.whelk.core.event.QueueOutcome
import app.whelk.core.event.QueueReason
import app.whelk.core.event.Role
import app.whelk.core.event.SessionError
import app.whelk.core.event.SessionEvent
import app.whelk.core.event.StopReason
import app.whelk.core.event.TranscriptMessage
import app.whelk.core.event.TranscriptState
import app.whelk.core.event.Verdict
import app.whelk.core.event.VerdictKind
import app.whelk.core.event.WhelkJson
import app.whelk.core.image.ImageDialect
import app.whelk.core.image.ImageGenerationClient
import app.whelk.core.image.ImageGenerationException
import app.whelk.core.image.ImageGenerationProblem
import app.whelk.core.image.ImageGenerationRequest
import app.whelk.core.net.OverlayEnrollment
import app.whelk.core.net.overlayProblem
import app.whelk.core.routing.ModelRouter
import app.whelk.core.routing.Route
import app.whelk.core.storage.Conversation
import app.whelk.core.storage.DRAFT_MESSAGE_ID
import app.whelk.core.storage.ForkUnfinishedTurnException
import app.whelk.core.storage.MentionGrant
import app.whelk.core.storage.Project
import app.whelk.core.storage.ProjectFile
import app.whelk.core.storage.ServerConfig
import app.whelk.core.storage.ServerKind
import app.whelk.core.trace.SpeedTrace
import app.whelk.export.TranscriptExportFile
import app.whelk.hubBearer
import app.whelk.net.OverlayConsent
import app.whelk.net.OverlayTunnel
import app.whelk.settings.allowedConnectors
import app.whelk.settings.cloudRefuses
import app.whelk.settings.serversAllowedBy
import app.whelk.usableChatBackends
import app.whelk.whelk
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import uniffi.whelk_core.ApprovalRung
import uniffi.whelk_core.ArmExposure
import uniffi.whelk_core.CommandRefusal
import uniffi.whelk_core.ComposerInput
import uniffi.whelk_core.FolderAction
import uniffi.whelk_core.FollowUpRoute
import uniffi.whelk_core.HubGitSource
import uniffi.whelk_core.LoopCommand
import uniffi.whelk_core.NetAction
import uniffi.whelk_core.OutboxEntry
import uniffi.whelk_core.OutboxState
import uniffi.whelk_core.PinnedFile
import uniffi.whelk_core.PresetConnectorCandidate
import uniffi.whelk_core.PricedConnector
import uniffi.whelk_core.ReadFile
import uniffi.whelk_core.RecapTurn
import uniffi.whelk_core.RosterRow
import uniffi.whelk_core.RouteOffers
import uniffi.whelk_core.RouterTask
import uniffi.whelk_core.RoutingRefusal
import uniffi.whelk_core.SealState
import uniffi.whelk_core.SessionMode
import uniffi.whelk_core.SignatureState
import uniffi.whelk_core.SystemPromptParts
import uniffi.whelk_core.TeamPolicy
import uniffi.whelk_core.automaticRoutingApplies
import uniffi.whelk_core.classifyTask
import uniffi.whelk_core.composeSystemPrompt
import uniffi.whelk_core.conversationPinsRoute
import uniffi.whelk_core.decodeRoutingRules
import uniffi.whelk_core.effectiveReasoningEffort
import uniffi.whelk_core.firstMessageTitle
import uniffi.whelk_core.followUpRoute
import uniffi.whelk_core.hubSpendRow
import uniffi.whelk_core.meetingSeed
import uniffi.whelk_core.meetingSystemPrompt
import uniffi.whelk_core.mentionGrantNamed
import uniffi.whelk_core.mentionIsBinary
import uniffi.whelk_core.mentionMaxBytes
import uniffi.whelk_core.mentionMaxCandidates
import uniffi.whelk_core.mentionMaxFiles
import uniffi.whelk_core.mentionNameMatches
import uniffi.whelk_core.mentionPrompt
import uniffi.whelk_core.mentionSnapshotFromFiles
import uniffi.whelk_core.mentionSniffBytes
import uniffi.whelk_core.mentionUnderGrant
import uniffi.whelk_core.mentionWalksInto
import uniffi.whelk_core.nextFollowUp
import uniffi.whelk_core.overlayPublicKeyFor
import uniffi.whelk_core.parseCommand
import uniffi.whelk_core.parseMentions
import uniffi.whelk_core.policyAllowsConnector
import uniffi.whelk_core.policyCapsRung
import uniffi.whelk_core.presetConnectorsLeftOff
import uniffi.whelk_core.presetConnectorsNotOffered
import uniffi.whelk_core.presetConnectorsToEnable
import uniffi.whelk_core.retryPlan
import uniffi.whelk_core.routeContinuation
import uniffi.whelk_core.routeOffers
import uniffi.whelk_core.routingRefusalKey
import uniffi.whelk_core.sealReasonKey
import uniffi.whelk_record.AgentBinding
import java.io.IOException
import java.util.UUID
import app.whelk.core.R as CoreR

/** The action a composer notice offers, so a notice that names a fix is not a dead end. */
enum class NoticeAction {
    ADD_SERVER,
    OPEN_SETTINGS,
    CHOOSE_MODEL,
}

/** A composer notice: the sentence, and an optional action that clears the block it names. */
data class ChatNotice(
    val text: String,
    val action: NoticeAction? = null,
)

class ChatViewModel(
    application: Application,
    val conversationId: String,
) : AndroidViewModel(application) {
    private val container = application.whelk

    private val sessionPrefs =
        application.getSharedPreferences("session_capabilities", Context.MODE_PRIVATE)
    private val researchKey = "research.$conversationId"
    private val _researchOn = MutableStateFlow(sessionPrefs.getBoolean(researchKey, false))
    val researchOn: StateFlow<Boolean> = _researchOn.asStateFlow()

    fun setResearch(on: Boolean) {
        _researchOn.value = on
        val editor = sessionPrefs.edit()
        if (on) editor.putBoolean(researchKey, true) else editor.remove(researchKey)
        editor.apply()
    }

    private val memoryKey = "memory.$conversationId"
    private val _memoryOn = MutableStateFlow(sessionPrefs.getBoolean(memoryKey, false))
    val memoryOn: StateFlow<Boolean> = _memoryOn.asStateFlow()

    fun setMemory(on: Boolean) {
        _memoryOn.value = on
        val editor = sessionPrefs.edit()
        if (on) editor.putBoolean(memoryKey, true) else editor.remove(memoryKey)
        editor.apply()
        if (_conversation.value?.mode == SessionMode.WORK) {
            setConnector(MEMORY_CONNECTOR, on)
        }
    }

    private val openCookie = SpeedTrace.begin(SpeedTrace.OPEN_CONVERSATION)
    private var openShown = false
    private var drawnTranscript: TranscriptState? = null
    private val pendingFlushes = java.util.concurrent.ConcurrentLinkedQueue<Int>()

    fun transcriptDrawn(drawn: TranscriptState) {
        if (drawn === drawnTranscript) return
        drawnTranscript = drawn
        if (!openShown && drawn.messages.isNotEmpty()) {
            openShown = true
            SpeedTrace.end(SpeedTrace.OPEN_CONVERSATION, openCookie)
        }
        while (true) {
            val cookie = pendingFlushes.poll() ?: break
            SpeedTrace.end(SpeedTrace.FLUSH_TO_FRAME, cookie)
        }
    }

    private val live = container.conversations.liveTranscript(conversationId)

    val transcript: StateFlow<TranscriptState?> =
        live.states.stateIn(viewModelScope, SharingStarted.Eagerly, null)

    val tailWait: StateFlow<TailWait?> =
        container.tails.tailWaits
            .map { waits -> waits[conversationId] }
            .stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), null)

    val imageServerUrl: String get() = container.settings.imageServerUrl

    val firstAnswerMessageId: StateFlow<String?> = container.settings.firstAnswerMessageId

    var lastImageProblem: String? = null
        private set

    var commandNoticeValue: ChatNotice? by mutableStateOf(null)
        private set
    var commandNotice: String?
        get() = commandNoticeValue?.text
        private set(value) {
            commandNoticeValue = value?.let { ChatNotice(it) }
        }

    var overlayConsentWanted: Intent? by mutableStateOf(null)
        private set

    fun clearCommandNotice() {
        commandNotice = null
    }

    var onCommandAccepted: () -> Unit = {}

    private fun loopArmedNotice(command: LoopCommand): String =
        if (command.maxSpendMicros == 0UL) {
            getApplication<Application>()
                .getString(CoreR.string.command_loop_armed_free, command.maxIterations.toString())
        } else {
            val units = command.maxSpendMicros.toDouble() / 1_000_000
            val amount =
                if (units < 0.01) {
                    String.format(java.util.Locale.US, "%.6f", units)
                } else {
                    String.format(java.util.Locale.US, "%.2f", units)
                }
            getApplication<Application>()
                .getString(
                    CoreR.string.command_loop_armed_capped,
                    command.maxIterations.toString(),
                    amount,
                )
        }

    private fun refusalSentence(
        refusal: CommandRefusal,
        args: List<String>,
    ): String {
        val context = getApplication<Application>()
        val first = args.firstOrNull().orEmpty()
        return when (refusal) {
            CommandRefusal.UNKNOWN_COMMAND -> context.getString(CoreR.string.command_unknown, first)
            CommandRefusal.UNKNOWN_FLAG -> context.getString(CoreR.string.command_unknown_flag, first)
            CommandRefusal.FLAG_NEEDS_VALUE ->
                context.getString(CoreR.string.command_flag_needs_value, first)
            CommandRefusal.ITERATIONS_OUT_OF_RANGE ->
                context.getString(CoreR.string.command_iterations_range, args.getOrElse(1) { "" })
            CommandRefusal.SPEND_NOT_AN_AMOUNT ->
                context.getString(CoreR.string.command_spend_amount, first)
            CommandRefusal.PROMPT_REQUIRED -> context.getString(CoreR.string.command_prompt_required)
            CommandRefusal.UNCLOSED_QUOTE ->
                context.getString(CoreR.string.command_unclosed_quote, first)
            CommandRefusal.TAKES_NO_ARGUMENTS ->
                context.getString(CoreR.string.command_takes_no_arguments, first)
            CommandRefusal.MODEL_REQUIRED ->
                context.getString(CoreR.string.command_model_required)
            CommandRefusal.FOLDER_NAME_REQUIRED ->
                context.getString(CoreR.string.command_folder_name_required)
            CommandRefusal.UNKNOWN_FOLDER_ACTION ->
                context.getString(CoreR.string.command_unknown_folder_action, first)
            CommandRefusal.UNKNOWN_NET_ACTION ->
                context.getString(CoreR.string.command_unknown_net_action, first)
        }
    }

    var wantsFolderPicker: Boolean by mutableStateOf(false)
        private set

    fun folderPicked(tree: android.net.Uri?) {
        val context = getApplication<Application>()
        if (tree == null) return
        viewModelScope.launch {
            val kept =
                runCatching {
                    context.contentResolver.takePersistableUriPermission(
                        tree,
                        android.content.Intent.FLAG_GRANT_READ_URI_PERMISSION,
                    )
                }.isSuccess
            if (!kept) {
                commandNotice = context.getString(CoreR.string.folder_not_kept)
                return@launch
            }
            val name =
                runCatching {
                    android.provider.DocumentsContract
                        .getTreeDocumentId(tree)
                        .substringAfterLast('/')
                        .substringAfterLast(':')
                }.getOrNull()
                    ?.takeIf { it.isNotEmpty() }
                    ?: tree.lastPathSegment.orEmpty().substringAfterLast('/')
            val token = tree.toString()
            val held = container.mentionGrants.grants()
            if (held.any { it.name == name && it.token != token }) {
                commandNotice = context.getString(CoreR.string.folder_name_taken, name)
                return@launch
            }
            container.mentionGrants.add(
                MentionGrant(
                    name = name,
                    token = token,
                    grantedAt = System.currentTimeMillis() / 1000,
                ),
            )
            commandNotice = context.getString(CoreR.string.folder_granted, name)
        }
    }

    fun folderPickerShown() {
        wantsFolderPicker = false
    }

    private fun runFolderCommand(action: FolderAction) {
        val context = getApplication<Application>()
        when (action) {
            is FolderAction.Add ->
                if (action.path.isNotEmpty()) {
                    commandNotice = context.getString(CoreR.string.folder_add_opens_picker)
                } else {
                    onCommandAccepted()
                    wantsFolderPicker = true
                }
            is FolderAction.List ->
                viewModelScope.launch {
                    val held = container.mentionGrants.grants()
                    onCommandAccepted()
                    commandNotice =
                        if (held.isEmpty()) {
                            context.getString(CoreR.string.folder_none_granted)
                        } else {
                            context.getString(
                                CoreR.string.folder_reachable,
                                held.joinToString(", ") { it.name },
                            )
                        }
                }
            is FolderAction.Forget ->
                viewModelScope.launch {
                    val held = container.mentionGrants.grants()
                    onCommandAccepted()
                    val grant = held.firstOrNull { it.name == action.name }
                    commandNotice =
                        if (grant == null) {
                            context.getString(CoreR.string.folder_not_granted, action.name)
                        } else {
                            container.mentionGrants.remove(grant.id)
                            runCatching {
                                context.contentResolver.releasePersistableUriPermission(
                                    android.net.Uri.parse(grant.token),
                                    android.content.Intent.FLAG_GRANT_READ_URI_PERMISSION,
                                )
                            }
                            context.getString(CoreR.string.folder_forgotten, action.name)
                        }
                }
        }
    }

    private fun runCommand(
        clearsDraft: Boolean = true,
        work: suspend (WhelkHubAdapter, String) -> String,
    ) {
        viewModelScope.launch {
            val context = getApplication<Application>()
            val record = container.conversations.conversation(conversationId)
            val host = record?.agentHost
            val sessionId = record?.agentSessionId
            val server =
                host?.let { h ->
                    container.servers.all().firstOrNull { it.baseUrl == h && it.kind.isAgentBackend }
                }
            if (sessionId == null || host.isNullOrEmpty() || server == null) {
                commandNotice = context.getString(CoreR.string.command_not_on_hub)
                return@launch
            }
            commandNotice =
                runCatching {
                    val answer =
                        work(
                            WhelkHubAdapter(
                                context,
                                host,
                                hubBearer(server.id, container.secrets, container.settings),
                                container.secrets.apiKey(server.id),
                            ),
                            sessionId,
                        )
                    if (clearsDraft) onCommandAccepted()
                    answer
                }.getOrElse { failure ->
                    (failure as? AdapterException)?.error?.userMessage(context)
                        ?: context.getString(
                            CoreR.string.command_loop_failed,
                            failure.message.orEmpty(),
                        )
                }
        }
    }

    fun overlayConsentAnswered(granted: Boolean) {
        overlayConsentWanted = null
        val context = getApplication<Application>()
        if (granted) {
            runNetCommand(NetAction.JOIN)
        } else {
            commandNotice = context.getString(CoreR.string.net_consent_refused)
        }
    }

    private fun runNetCommand(action: NetAction) {
        viewModelScope.launch(Dispatchers.IO) {
            val context = getApplication<Application>()
            val server = _servers.value.firstOrNull { it.kind == ServerKind.WHELK_DAEMON }
            if (server == null) {
                commandNoticeValue =
                    ChatNotice(context.getString(CoreR.string.net_no_server), NoticeAction.ADD_SERVER)
                return@launch
            }
            val tunnel = OverlayTunnel(context)
            if (action == NetAction.STATUS) {
                commandNotice =
                    if (tunnel.isUp()) {
                        context.getString(
                            CoreR.string.net_joined,
                            container.overlay.address(),
                            container.overlay
                                .invite()
                                ?.endpoint
                                .orEmpty(),
                        )
                    } else {
                        context.getString(CoreR.string.net_off)
                    }
                return@launch
            }

            val token = container.secrets.apiKey(server.id)
            val device = container.overlay.deviceId()
            if (action == NetAction.OPEN) {
                commandNotice =
                    OverlayEnrollment
                        .openPort(server.baseUrl, token)
                        .fold(
                            onSuccess = {
                                context.getString(CoreR.string.net_port_opened, it.how, it.port)
                            },
                            onFailure = { it.overlayProblem().userMessage(context) },
                        )
                return@launch
            }
            if (action == NetAction.LEAVE) {
                tunnel.takeDown()
                commandNotice =
                    OverlayEnrollment
                        .leave(server.baseUrl, token, device)
                        .fold(
                            onSuccess = {
                                container.overlay.forget()
                                context.getString(CoreR.string.net_off)
                            },
                            onFailure = { it.overlayProblem().userMessage(context) },
                        )
                return@launch
            }

            val ask = OverlayConsent.intentIfWanted(context)
            if (ask != null) {
                overlayConsentWanted = ask
                commandNotice = context.getString(CoreR.string.net_consent_wanted)
                return@launch
            }

            val privateKey = container.overlay.privateKey()
            val publicKey =
                runCatching { overlayPublicKeyFor(privateKey) }.getOrNull()
                    ?: run {
                        commandNotice = context.getString(CoreR.string.net_key_unreadable)
                        return@launch
                    }
            OverlayEnrollment
                .enroll(server.baseUrl, token, device, publicKey)
                .onSuccess { enrollment ->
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
                        .onSuccess {
                            container.overlay.remember(enrollment.address)
                            container.overlay.keepInvite(
                                uniffi.whelk_core.OverlayInvite(
                                    enrollment.serverEndpoint,
                                    enrollment.serverPublicKey,
                                    enrollment.reach,
                                ),
                            )
                            commandNotice =
                                context.getString(
                                    CoreR.string.net_joined,
                                    enrollment.address,
                                    enrollment.serverEndpoint,
                                )
                        }.onFailure {
                            OverlayEnrollment.leave(server.baseUrl, token, device)
                            commandNotice = context.getString(CoreR.string.net_tunnel_refused)
                        }
                }.onFailure { commandNotice = it.overlayProblem().userMessage(context) }
        }
    }

    private fun stopSentence(stopped: Boolean): String =
        getApplication<Application>()
            .getString(
                if (stopped) {
                    CoreR.string.command_loop_stopped
                } else {
                    CoreR.string.command_no_loop_running
                },
            )

    private fun spendSentence(status: WhelkHubAdapter.LoopStatus): String {
        val context = getApplication<Application>()
        val row =
            hubSpendRow(
                status.spentMicros?.toULong(),
                status.active,
                status.spendCapMicros?.toULong(),
                status.loopSpentMicros?.toULong(),
            ) ?: return context.getString(CoreR.string.command_spend_unsupported)
        val cap = row.loopCap
        val used = row.loopUsed
        return if (cap != null && used != null) {
            context.getString(CoreR.string.command_spend_with_loop, row.spent, cap, used)
        } else {
            context.getString(CoreR.string.command_spend_session, row.spent)
        }
    }

    private fun noteImagesWithheld() {
        commandNotice = getApplication<Application>().getString(R.string.armed_images_withheld)
    }

    private fun switchModel(model: String) {
        viewModelScope.launch {
            val context = getApplication<Application>()
            val conversation = container.conversations.conversation(conversationId)
            if (conversation?.mode == SessionMode.WORK) {
                runCommand { adapter, session ->
                    adapter.setModel(session, model)
                    container.conversations.update(conversation.copy(modelId = model))
                    context.getString(CoreR.string.command_model_next_turn, model)
                }
                return@launch
            }
            val server =
                container.servers.all().firstOrNull { it.id == conversation?.serverId }
                    ?: ModelRouter.automaticRow(
                        container.servers.all().usableChatBackends(container.secrets, container.settings),
                    )
            if (conversation == null || server == null) {
                commandNoticeValue =
                    ChatNotice(
                        context.getString(CoreR.string.command_no_server),
                        NoticeAction.ADD_SERVER,
                    )
                return@launch
            }
            val known =
                runCatching { container.servers.refreshModels(server) }
                    .map { it.flatMap { entry -> entry.models } }
            commandNotice =
                when {
                    known.isFailure -> {
                        val failure = known.exceptionOrNull()
                        (failure as? AdapterException)?.error?.userMessage(context)
                            ?: context.getString(
                                CoreR.string.command_loop_failed,
                                failure?.message.orEmpty(),
                            )
                    }
                    known.getOrDefault(emptyList()).none { it.id == model } ->
                        context.getString(CoreR.string.command_model_unknown, server.name, model)
                    else ->
                        runCatching {
                            container.conversations.update(conversation.copy(modelId = model))
                            onCommandAccepted()
                            context.getString(CoreR.string.command_model_switched, model)
                        }.getOrElse { failure ->
                            context.getString(
                                CoreR.string.command_loop_failed,
                                failure.message.orEmpty(),
                            )
                        }
                }
        }
    }

    private fun armLoop(command: LoopCommand) {
        viewModelScope.launch {
            val record = container.conversations.conversation(conversationId)
            val host = record?.agentHost
            val sessionId = record?.agentSessionId
            val server =
                host?.let { h ->
                    container.servers.all().firstOrNull { it.baseUrl == h && it.kind.isAgentBackend }
                }
            val context = getApplication<Application>()
            if (sessionId == null || host.isNullOrEmpty() || server == null) {
                commandNoticeValue =
                    ChatNotice(
                        context.getString(CoreR.string.command_needs_hub),
                        NoticeAction.ADD_SERVER,
                    )
                return@launch
            }
            commandNotice =
                runCatching {
                    WhelkHubAdapter(
                        getApplication(),
                        host,
                        hubBearer(server.id, container.secrets, container.settings),
                        container.secrets.apiKey(server.id),
                    ).startLoop(
                        sessionId = sessionId,
                        prompt = command.prompt,
                        maxIterations = command.maxIterations,
                        doneMarker = command.doneMarker,
                        maxSpendMicros = command.maxSpendMicros,
                    )
                    onCommandAccepted()
                    loopArmedNotice(command)
                }.getOrElse { failure ->
                    val error = (failure as? AdapterException)?.error
                    when {
                        error is AdapterError.Http && error.status == 409 ->
                            context.getString(CoreR.string.command_loop_already_running)
                        error != null -> error.userMessage(context)
                        else ->
                            context.getString(
                                CoreR.string.command_loop_failed,
                                failure.message.orEmpty(),
                            )
                    }
                }
        }
    }

    suspend fun generateImage(prompt: String): MessageAttachment? {
        lastImageProblem = null
        val trimmed = prompt.trim()
        val server = container.settings.imageServerUrl
        if (trimmed.isEmpty()) return null
        if (server.isBlank()) {
            lastImageProblem =
                ImageGenerationProblem.NotConfigured.message(getApplication())
            return null
        }
        val client =
            ImageGenerationClient(
                baseUrl = server,
                dialect = ImageDialect.fromWire(container.settings.imageDialect),
            )
        val model = container.settings.imageModel.trim()
        return try {
            val bytes =
                client.generate(
                    ImageGenerationRequest(
                        prompt = trimmed,
                        model = model.ifEmpty { null },
                    ),
                )
            val mimeType = ImageGenerationClient.mimeType(bytes)
            MessageAttachment(
                kind = MessageAttachment.Kind.IMAGE,
                mimeType = mimeType,
                filename = "generated." + mimeType.substringAfter('/'),
                base64 = Base64.encodeToString(bytes, Base64.NO_WRAP),
            )
        } catch (failure: ImageGenerationException) {
            lastImageProblem = failure.problem.message(getApplication())
            null
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (failure: Throwable) {
            lastImageProblem =
                ImageGenerationProblem.Transport(failure.toString()).message(getApplication())
            null
        }
    }

    private val _conversation = MutableStateFlow<Conversation?>(null)
    val conversation: StateFlow<Conversation?> = _conversation.asStateFlow()

    val changes =
        ChangesController(viewModelScope, container.appContext) {
            val sessionId = _conversation.value?.agentSessionId
            val adapter = hub()
            if (sessionId != null && adapter != null) adapter to sessionId else null
        }

    private val _checkpoints = MutableStateFlow<List<WhelkHubAdapter.Checkpoint>>(emptyList())
    val checkpoints: StateFlow<List<WhelkHubAdapter.Checkpoint>> = _checkpoints.asStateFlow()

    private val _checkpointsFailed = MutableStateFlow(false)
    val checkpointsFailed: StateFlow<Boolean> = _checkpointsFailed.asStateFlow()

    private val _rewindNotice = MutableStateFlow<String?>(null)
    val rewindNotice: StateFlow<String?> = _rewindNotice.asStateFlow()

    var modelGapNoticeValue: ChatNotice? by mutableStateOf(null)
        private set
    var modelGapNotice: String?
        get() = modelGapNoticeValue?.text
        private set(value) {
            modelGapNoticeValue = value?.let { ChatNotice(it) }
        }

    fun checkModelGap() {
        viewModelScope.launch {
            if (_conversation.value?.mode == SessionMode.WORK) return@launch
            modelGapNoticeValue =
                hub()?.modelGap()?.let { ChatNotice(it, NoticeAction.CHOOSE_MODEL) }
        }
    }

    /** The seats a council could fan to on this session (WHK-608). */
    suspend fun councilSeats(): List<uniffi.whelk_core.CouncilSeatOption> {
        val sessionId = _conversation.value?.agentSessionId ?: return emptyList()
        val adapter = hub() ?: return emptyList()
        return runCatching { adapter.councilSeats(sessionId) }.getOrDefault(emptyList())
    }

    /** Start a council on this session (WHK-608). */
    suspend fun startCouncil(
        text: String,
        seats: List<uniffi.whelk_core.HubCouncilSeat>,
        review: Boolean,
        chairman: String?,
    ): Boolean {
        val sessionId = _conversation.value?.agentSessionId ?: return false
        val adapter = hub() ?: return false
        return runCatching {
            adapter.startCouncil(sessionId, text, seats, review, chairman)
            true
        }.getOrDefault(false)
    }

    private val _connectors = MutableStateFlow<List<WhelkHubAdapter.ConnectorInfo>>(emptyList())
    val connectors: StateFlow<List<WhelkHubAdapter.ConnectorInfo>> = _connectors.asStateFlow()

    private val _brought =
        MutableStateFlow(WhelkHubAdapter.BroughtConnectors(gatewayEnabled = false, brought = emptyList()))
    val brought: StateFlow<WhelkHubAdapter.BroughtConnectors> = _brought.asStateFlow()

    private val _connectorsFailed = MutableStateFlow(false)
    val connectorsFailed: StateFlow<Boolean> = _connectorsFailed.asStateFlow()

    private val _sessionMcpServers = MutableStateFlow<List<WhelkHubAdapter.NamedMcpServer>>(emptyList())
    val sessionMcpServers: StateFlow<List<WhelkHubAdapter.NamedMcpServer>> = _sessionMcpServers.asStateFlow()

    private val _connectorsReadOnly = MutableStateFlow(false)
    val connectorsReadOnly: StateFlow<Boolean> = _connectorsReadOnly.asStateFlow()

    private val _presetLeftOff = MutableStateFlow<Set<String>>(emptySet())
    val presetLeftOff: StateFlow<Set<String>> = _presetLeftOff.asStateFlow()

    private val _presetNotOffered = MutableStateFlow<List<String>>(emptyList())
    val presetNotOffered: StateFlow<List<String>> = _presetNotOffered.asStateFlow()

    private val _connectorError = MutableStateFlow<String?>(null)
    val connectorError: StateFlow<String?> = _connectorError.asStateFlow()

    private val _connectorAuthUrl = MutableStateFlow<String?>(null)
    val connectorAuthUrl: StateFlow<String?> = _connectorAuthUrl.asStateFlow()

    private val _plugins = MutableStateFlow<List<WhelkHubAdapter.PluginRow>>(emptyList())
    val plugins: StateFlow<List<WhelkHubAdapter.PluginRow>> = _plugins.asStateFlow()

    private val _pluginsFailed = MutableStateFlow(false)
    val pluginsFailed: StateFlow<Boolean> = _pluginsFailed.asStateFlow()

    private val _pluginBusy = MutableStateFlow<Set<String>>(emptySet())
    val pluginBusy: StateFlow<Set<String>> = _pluginBusy.asStateFlow()

    private val _pluginError = MutableStateFlow<String?>(null)
    val pluginError: StateFlow<String?> = _pluginError.asStateFlow()

    private val _servers = MutableStateFlow<List<ServerConfig>>(emptyList())
    val servers: StateFlow<List<ServerConfig>> = _servers.asStateFlow()

    private val _lastRoute = MutableStateFlow<String?>(null)
    val lastRoute: StateFlow<String?> = _lastRoute.asStateFlow()

    private val _lastAnswer = MutableStateFlow<UpstreamAnswer?>(null)
    private val _transport = MutableStateFlow<TransportStatus?>(null)
    val transport: StateFlow<TransportStatus?> = _transport.asStateFlow()
    val lastAnswer: StateFlow<UpstreamAnswer?> = _lastAnswer.asStateFlow()

    private val _refusal = MutableStateFlow<String?>(null)
    val refusal: StateFlow<String?> = _refusal.asStateFlow()

    private val _sealWarning = MutableStateFlow<String?>(null)
    val sealWarning: StateFlow<String?> = _sealWarning.asStateFlow()

    private fun sealResource(key: String): Int =
        when (key) {
            "seal_rewritten" -> R.string.seal_rewritten
            "seal_removed" -> R.string.seal_removed
            "seal_reordered" -> R.string.seal_reordered
            else -> throw IllegalStateException(
                "whelk-core named a seal break this build has no sentence for: $key. " +
                    "Add it to strings.xml in every language rather than rendering nothing.",
            )
        }

    private suspend fun refreshSealWarning() {
        val app = getApplication<Application>()
        val report = container.conversations.sealReport(conversationId)
        val state = report.state
        val signature = report.signature
        _sealWarning.value =
            when (state) {
                is SealState.Broken -> app.getString(sealResource(sealReasonKey(state.reason)))
                SealState.Unsealed -> null
                SealState.Intact ->
                    if (signature == SignatureState.FORGED) {
                        app.getString(R.string.seal_forged)
                    } else {
                        null
                    }
            }
    }

    private val _movedNotice = MutableStateFlow<String?>(null)
    val movedNotice: StateFlow<String?> = _movedNotice.asStateFlow()

    private fun movedSentence(
        reason: RoutingRefusal,
        server: String,
    ): String =
        getApplication<Application>().getString(
            when (reason) {
                RoutingRefusal.ON_DEVICE_TOO_LONG -> CoreR.string.moved_on_device_too_long
                RoutingRefusal.ON_DEVICE_NOT_DOWNLOADED ->
                    CoreR.string.moved_on_device_not_downloaded
                RoutingRefusal.ON_DEVICE_UNSUPPORTED ->
                    CoreR.string.moved_on_device_unsupported
                RoutingRefusal.NO_SERVER -> CoreR.string.moved_no_server
            },
            server,
        )

    fun clearRefusal() {
        _refusal.value = null
    }

    fun shareHadNowhereToGo() {
        _refusal.value = getApplication<Application>().getString(R.string.export_no_chooser)
    }

    suspend fun exportMarkdown(): Uri? =
        exportTranscript("md") { title ->
            container.conversations.exportMarkdown(conversationId, title)
        }

    suspend fun exportJson(): Uri? =
        exportTranscript("json") { title ->
            container.conversations.exportJson(conversationId, title)
        }

    private suspend fun exportTranscript(
        fileExtension: String,
        render: suspend (String) -> String,
    ): Uri? =
        withContext(Dispatchers.IO) {
            val app = getApplication<Application>()
            val title = _conversation.value?.title ?: app.getString(R.string.export_untitled)
            val body =
                try {
                    render(title)
                } catch (failure: LogDecodeException) {
                    _refusal.value = app.getString(R.string.export_failed)
                    return@withContext null
                }
            try {
                TranscriptExportFile.write(app, title, body, fileExtension)
            } catch (failure: IOException) {
                _refusal.value = app.getString(R.string.export_write_failed)
                null
            }
        }

    suspend fun judge(
        messageId: String,
        kind: VerdictKind,
        correction: String?,
    ) {
        val sessionId = _conversation.value?.agentSessionId
        val adapter = hub()
        val outcome =
            if (sessionId != null && adapter != null) {
                runCatching { adapter.verdict(sessionId, messageId, kind.wire, correction) }
            } else {
                runCatching {
                    container.conversations.append(
                        conversationId,
                        listOf(
                            SessionEvent.Judged(
                                Verdict(messageId = messageId, verdict = kind, correction = correction),
                            ),
                        ),
                    )
                }
            }
        outcome.onFailure { failure ->
            _refusal.value =
                getApplication<Application>().getString(R.string.judge_failed, failure.message.orEmpty())
        }
    }

    suspend fun openChild(child: ChildSessionView): String? {
        val parent = _conversation.value
        val id =
            parent?.let {
                runCatching { attachChildSession(container.conversations, it, child) }.getOrNull()
            }
        if (id == null) {
            _refusal.value = getApplication<Application>().getString(R.string.child_session_open_failed)
            return null
        }
        container.tails.release(id)
        container.tails.attach(id)
        return id
    }

    fun keepReading() {
        _sealWarning.value = null
    }

    suspend fun startSealedCopy(): String? {
        val app = getApplication<Application>()
        val copy =
            try {
                container.conversations.startSealedCopy(conversationId)
            } catch (refusal: ForkUnfinishedTurnException) {
                null
            } catch (failure: LogDecodeException) {
                _refusal.value = app.getString(R.string.seal_copy_failed)
                return null
            }
        if (copy == null) _refusal.value = app.getString(R.string.seal_copy_nothing_finished)
        return copy?.id
    }

    suspend fun fork(messageId: String): String? =
        try {
            container.conversations.fork(conversationId, messageId)?.id
        } catch (refusal: ForkUnfinishedTurnException) {
            _refusal.value = getApplication<Application>().getString(R.string.fork_turn_unfinished)
            null
        } catch (failure: LogDecodeException) {
            _refusal.value = getApplication<Application>().getString(R.string.fork_failed)
            null
        }

    private val _turnRunning = MutableStateFlow(false)
    val turnRunning: StateFlow<Boolean> = _turnRunning

    private var turn: Job? = null
        set(job) {
            field = job
            _turnRunning.value = job?.isActive == true
            job?.invokeOnCompletion { if (turn === job) _turnRunning.value = false }
        }

    val isStreaming: Boolean get() = turn?.isActive == true

    private suspend fun effectiveSystemPrompt(conversation: Conversation?): String? {
        val projectId = conversation?.projectId
        val project = projectId?.let { container.projects.project(it) }
        val files =
            if (projectId == null || project == null) {
                emptyList()
            } else {
                container.projects.files(projectId)
            }
        return composeSystemPrompt(
            systemPromptParts(
                conversation = conversation?.systemPrompt,
                appDefault = container.settings.defaultSystemPrompt.value,
                project = project,
                files = files,
            ),
        )
    }

    private fun hub(): WhelkHubAdapter? {
        val conversation = _conversation.value ?: return null
        val host = conversation.agentHost ?: return null
        val server =
            _servers.value.firstOrNull { it.baseUrl == host && it.kind.isAgentBackend }
                ?: return null
        return WhelkHubAdapter(
            context = container.appContext,
            baseUrl = host,
            bearerToken = hubBearer(server.id, container.secrets, container.settings),
            member = container.secrets.apiKey(server.id),
        )
    }

    private fun catalogHub(): WhelkHubAdapter? {
        val server = selectCatalogServer(_servers.value) ?: return null
        return WhelkHubAdapter(
            context = container.appContext,
            baseUrl = server.baseUrl,
            bearerToken = hubBearer(server.id, container.secrets, container.settings),
            member = container.secrets.apiKey(server.id),
        )
    }

    sealed interface DevicesState {
        data object Loading : DevicesState

        data object NoServer : DevicesState

        data object Failed : DevicesState

        data class Loaded(
            val devices: List<uniffi.whelk_core.HubDevice>,
        ) : DevicesState
    }

    private val _devices = MutableStateFlow<DevicesState>(DevicesState.Loading)

    val devices: StateFlow<DevicesState> = _devices

    fun loadDevices() {
        _devices.value = DevicesState.Loading
        val adapter = catalogHub()
        if (adapter == null) {
            _devices.value = DevicesState.NoServer
            return
        }
        viewModelScope.launch {
            _devices.value =
                runCatching { adapter.devices() }
                    .map { DevicesState.Loaded(it) as DevicesState }
                    .getOrElse { DevicesState.Failed }
        }
    }

    sealed interface SkillsState {
        data object Loading : SkillsState

        data object NoServer : SkillsState

        data object Failed : SkillsState

        data class Loaded(
            val skills: List<uniffi.whelk_core.HubSkill>,
        ) : SkillsState
    }

    private val skillsKey = "skills.$conversationId"

    private val _skills = MutableStateFlow<SkillsState>(SkillsState.Loading)

    val skills: StateFlow<SkillsState> = _skills

    private val _enabledSkills = MutableStateFlow(sessionPrefs.getStringSet(skillsKey, emptySet()).orEmpty())

    val enabledSkills: StateFlow<Set<String>> = _enabledSkills.asStateFlow()

    fun loadSkills() {
        _skills.value = SkillsState.Loading
        val adapter = catalogHub()
        if (adapter == null) {
            _skills.value = SkillsState.NoServer
            return
        }
        viewModelScope.launch {
            _skills.value =
                runCatching { adapter.skills() }
                    .map { SkillsState.Loaded(it) as SkillsState }
                    .getOrElse { SkillsState.Failed }
        }
    }

    fun toggleSkill(
        id: String,
        on: Boolean,
    ) {
        val next = _enabledSkills.value.toMutableSet()
        if (on) next.add(id) else next.remove(id)
        _enabledSkills.value = next
        val editor = sessionPrefs.edit()
        if (next.isEmpty()) editor.remove(skillsKey) else editor.putStringSet(skillsKey, next)
        editor.apply()
    }

    private val _attachments = MutableStateFlow<Map<String, List<MessageAttachment>>>(emptyMap())

    val attachments: StateFlow<Map<String, List<MessageAttachment>>> = _attachments

    init {
        viewModelScope.launch {
            _conversation.value = container.conversations.conversation(conversationId)
            _servers.value = container.servers.all()
            reloadAttachments()
            checkModelGap()

            val conversation = _conversation.value
            val sessionId = conversation?.agentSessionId
            if (sessionId != null) {
                container.tails.attach(conversationId)
            }
            drainFollowUps()
        }
        viewModelScope.launch {
            transcript.first { it != null }
            refreshSealWarning()
        }
    }

    fun send(
        text: String,
        attachments: List<MessageAttachment> = emptyList(),
    ): Boolean {
        val typed = text.trim()
        val opened = transcript.value ?: return false
        if (typed.isEmpty() && attachments.isEmpty()) return false

        when (val input = parseCommand(typed)) {
            is ComposerInput.Message -> cancelRetryLater()
            is ComposerInput.Invalid -> {
                commandNotice = refusalSentence(input.refusal, input.args)
                return false
            }
            is ComposerInput.Stop -> {
                runCommand { adapter, session -> stopSentence(adapter.stopLoop(session)) }
                return false
            }
            is ComposerInput.Net -> {
                runNetCommand(input.action)
                return false
            }
            is ComposerInput.Spend -> {
                runCommand(clearsDraft = false) { adapter, session ->
                    spendSentence(adapter.loopStatus(session))
                }
                return false
            }
            is ComposerInput.Model -> {
                switchModel(input.model)
                return false
            }
            is ComposerInput.Folder -> {
                runFolderCommand(input.action)
                return false
            }
            is ComposerInput.Loop -> {
                armLoop(input.command)
                return false
            }
        }
        if (_conversation.value?.agentSessionId == null) {
            cloudRefusal(_conversation.value?.serverId)?.let {
                _refusal.value = it
                return false
            }
        }
        val carried = attachments.take(MAX_ATTACHMENTS_PER_TURN)
        val route =
            followUpRoute(
                turnRunning = isStreaming || opened.turnRunning,
                followUpsWaiting = opened.queuedPrompts.any { it.isFollowUp },
                steers = false,
            )
        if (route != FollowUpRoute.SEND) {
            queueFollowUp(typed, carried)
            return true
        }
        val withDocuments = DocumentIngest.promptText(typed, carried)
        val untitled = _conversation.value?.title.let { it.isNullOrBlank() || it == NEW_CHAT_TITLE }
        val namesTheConversation = untitled

        _movedNotice.value = null

        turn =
            viewModelScope.launch {
                try {
                    // The grant read and the Storage Access Framework tree walk
                    // are disk and IPC I/O. They ran on the main thread, before
                    // the message was appended, and a large granted folder was
                    // an ANR (RD-835).
                    val mentionSnapshots = withContext(Dispatchers.IO) { resolveMentions(withDocuments) }
                    val prompt = withBoardNote(mentionPrompt(withDocuments, encodedSnapshots(mentionSnapshots)))
                    val store = container.conversations
                    val userMessageId = UUID.randomUUID().toString()

                    store.append(
                        conversationId,
                        listOf(
                            SessionEvent.Start(MessageStart(messageId = userMessageId, role = Role.USER)),
                            SessionEvent.Delta(
                                MessageDelta(userMessageId, Channel.TEXT, typed),
                            ),
                            SessionEvent.End(MessageEnd(userMessageId, StopReason.NATURAL)),
                        ),
                    )
                    if (namesTheConversation) {
                        val title = firstMessageTitle(typed, carried.firstNotNullOfOrNull { it.filename }, "Attachment")
                        withContext(NonCancellable) { runCatching { store.setTitle(conversationId, title) } }
                        _conversation.value = store.conversation(conversationId)
                    }

                    if (mentionSnapshots.isNotEmpty()) {
                        withContext(NonCancellable) {
                            runCatching {
                                container.conversations.append(
                                    conversationId,
                                    mentionSnapshots.map {
                                        SessionEvent.Mention(it.copy(messageId = userMessageId))
                                    },
                                )
                            }
                        }
                    }

                    if (carried.isNotEmpty()) {
                        withContext(NonCancellable) {
                            container.attachments.save(conversationId, userMessageId, carried)
                        }
                        reloadAttachments()
                    }

                    val conversation = _conversation.value

                    val armedSession = conversation?.agentSessionId
                    if (armedSession != null) {
                        val images = carried.filter { it.kind.isImagePart }.map { it.dataUrl }
                        sendToArmedSession(armedSession, prompt, images, userMessageId)
                        return@launch
                    }

                    runChatTurn(conversation, prompt)
                } catch (cancelled: kotlinx.coroutines.CancellationException) {
                    throw cancelled
                } catch (unreadable: LogDecodeException) {
                    _refusal.value =
                        container.appContext.getString(app.whelk.core.R.string.error_log_unreadable)
                } catch (failure: Exception) {
                    _refusal.value = container.appContext.getString(R.string.record_write_refused)
                }
            }
        turn?.invokeOnCompletion { drainFollowUps() }
        return true
    }

    private val _sendingFollowUp = MutableStateFlow<String?>(null)

    val sendingFollowUp: StateFlow<String?> = _sendingFollowUp

    private fun queueFollowUp(
        typed: String,
        carried: List<MessageAttachment>,
    ) {
        viewModelScope.launch {
            try {
                val id = UUID.randomUUID().toString()
                container.conversations.append(
                    conversationId,
                    listOf(SessionEvent.Queued(PromptQueued(id, typed, QueueReason.FOLLOW_UP))),
                )
                if (carried.isNotEmpty()) {
                    withContext(NonCancellable) { container.attachments.save(conversationId, id, carried) }
                    reloadAttachments()
                }
                drainFollowUps()
            } catch (cancelled: kotlinx.coroutines.CancellationException) {
                throw cancelled
            } catch (failure: Exception) {
                _refusal.value = container.appContext.getString(R.string.record_write_refused)
            }
        }
    }

    private val drainLock = Mutex()

    fun drainFollowUps() {
        viewModelScope.launch { drainLock.withLock { drainNext() } }
    }

    private suspend fun drainNext() {
        if (_sendingFollowUp.value != null || isStreaming) return
        if (!container.drainer.claim(conversationId)) return
        val state = runCatching { live.now() }.getOrNull() ?: return container.drainer.release(conversationId)
        val armed = _conversation.value?.mode == SessionMode.WORK
        val idle = state.phase.isIdle
        val entries =
            state.queuedPrompts.map {
                OutboxEntry(it.id, it.isFollowUp, OutboxState.valueOf(it.state.name))
            }
        val next = nextFollowUp(entries, armed, idle, false) ?: return container.drainer.release(conversationId)
        if (armed) postFollowUp(next) else deliverFollowUp(next)
    }

    override fun onCleared() {
        container.drainer.drain(conversationId)
    }

    fun retryFollowUp(id: String) {
        if (_sendingFollowUp.value == null && container.drainer.claim(conversationId)) postFollowUp(id)
    }

    fun cancelFollowUp(id: String) {
        viewModelScope.launch {
            runCatching {
                container.conversations.append(
                    conversationId,
                    listOf(SessionEvent.Dequeued(PromptDequeued(id, QueueOutcome.CANCELLED))),
                )
            }
            drainFollowUps()
        }
    }

    private fun encodedSnapshots(snapshots: List<ContextSnapshot>) =
        WhelkJson.encodeToString(
            kotlinx.serialization.builtins.ListSerializer(ContextSnapshot.serializer()),
            snapshots,
        )

    private suspend fun mentionedFollowUp(
        id: String,
        text: String,
    ): String {
        val snapshots = withContext(Dispatchers.IO) { resolveMentions(text) }
        if (snapshots.isNotEmpty()) {
            container.conversations.append(
                conversationId,
                snapshots.map { SessionEvent.Mention(it.copy(messageId = id)) },
            )
        }
        return mentionPrompt(text, encodedSnapshots(snapshots))
    }

    private fun deliverFollowUp(id: String) {
        _sendingFollowUp.value = id
        turn =
            viewModelScope.launch {
                try {
                    val store = container.conversations
                    val text =
                        live
                            .now()
                            .queuedPrompts
                            .firstOrNull { it.id == id }
                            ?.text
                            .orEmpty()
                    val files = container.attachments.forHistory(conversationId)[id].orEmpty()
                    val prompt = mentionedFollowUp(id, DocumentIngest.promptText(text, files))
                    val sent = listOf(SessionEvent.Dequeued(PromptDequeued(id, QueueOutcome.SENT)))
                    store.append(conversationId, store.withFollowUps(conversationId, sent))
                    _sendingFollowUp.value = null
                    runChatTurn(_conversation.value, prompt, live.now().messages)
                } catch (cancelled: kotlinx.coroutines.CancellationException) {
                    throw cancelled
                } catch (failure: Exception) {
                    _refusal.value = container.appContext.getString(R.string.record_write_refused)
                } finally {
                    _sendingFollowUp.value = null
                }
            }
        turn?.invokeOnCompletion {
            container.drainer.release(conversationId)
            drainFollowUps()
        }
    }

    private fun postFollowUp(id: String) {
        val session = _conversation.value?.agentSessionId
        val adapter = hub()
        if (session == null || adapter == null) return container.drainer.release(conversationId)
        _sendingFollowUp.value = id
        viewModelScope.launch {
            val queued = runCatching { live.now() }.getOrNull()?.queuedPrompts?.firstOrNull { it.id == id }
            val files = container.attachments.forHistory(conversationId)[id].orEmpty()
            val images = files.filter { it.kind.isImagePart }.map { it.dataUrl }
            val outcome =
                runCatching {
                    val prompt = mentionedFollowUp(id, DocumentIngest.promptText(queued?.text.orEmpty(), files))
                    if (adapter.sendMessage(session, prompt, id, images)) noteImagesWithheld()
                }.fold({ QueueOutcome.DELIVERED }, { QueueOutcome.FAILED })
            runCatching {
                container.conversations.append(
                    conversationId,
                    listOf(SessionEvent.Dequeued(PromptDequeued(id, outcome))),
                )
            }
            _sendingFollowUp.value = null
            container.drainer.release(conversationId)
            if (outcome == QueueOutcome.DELIVERED) drainFollowUps()
        }
    }

    suspend fun documents() = container.conversations.documents(conversationId)

    private suspend fun withBoardNote(prompt: String): String {
        if (_conversation.value?.mode != SessionMode.WORK) return prompt
        val note = container.conversations.boardNote(conversationId) ?: return prompt
        return "$note\n\n$prompt"
    }

    fun retryLastTurn(): Boolean {
        if (isStreaming || _conversation.value?.mode == SessionMode.WORK) return false
        cancelRetryLater()
        _movedNotice.value = null
        turn =
            viewModelScope.launch {
                try {
                    val messages = live.now().messages
                    val plan = retryPlan(messages.map { it.role.name.lowercase() }) ?: return@launch
                    val kept = messages.take(plan.keep.toInt())
                    runChatTurn(
                        conversation = _conversation.value,
                        prompt = kept.last().text,
                        messages = kept,
                        supersedes = plan.supersedes?.let { messages[it.toInt()].id },
                    )
                } catch (cancelled: kotlinx.coroutines.CancellationException) {
                    throw cancelled
                } catch (unreadable: LogDecodeException) {
                    _refusal.value =
                        container.appContext.getString(app.whelk.core.R.string.error_log_unreadable)
                } catch (failure: Exception) {
                    _refusal.value = container.appContext.getString(R.string.record_write_refused)
                }
            }
        turn?.invokeOnCompletion { drainFollowUps() }
        return true
    }

    /**
     * Retry a failed armed turn by re-prompting the session with the last user
     * message. An agent session is bound to one model, so there is no
     * continue-on-another-route; the agent attempts the task again.
     */
    fun retryArmedTurn(): Boolean {
        val session = _conversation.value?.agentSessionId ?: return false
        if (isStreaming) return false
        cancelRetryLater()
        turn =
            viewModelScope.launch {
                val last = live.now().messages.lastOrNull { it.role == Role.USER } ?: return@launch
                sendToArmedSession(session, last.text, emptyList(), last.id)
            }
        turn?.invokeOnCompletion { drainFollowUps() }
        return true
    }

    private suspend fun sendToArmedSession(
        session: String,
        prompt: String,
        images: List<String>,
        messageId: String,
    ) {
        val store = container.conversations
        val adapter = hub()
        if (adapter == null) {
            store.append(conversationId, unroutable("router: armed but no backend"))
            return
        }
        _lastRoute.value = harnessDisplayName(_conversation.value?.agentHarness)
        runCatching { adapter.sendMessage(session, prompt, images = images, messageId = messageId) }
            .onSuccess { withheld -> if (withheld) noteImagesWithheld() }
            .onFailure { failure ->
                store.append(
                    conversationId,
                    listOf(
                        SessionEvent.Failure(
                            SessionError(
                                code = ErrorCode.NETWORK,
                                message =
                                    getApplication<Application>()
                                        .getString(app.whelk.core.R.string.agent_send_failed),
                                underlying = failure.toString(),
                                messageKey = ErrorReason.AGENT_SEND_FAILED,
                            ),
                        ),
                    ),
                )
            }
    }

    private val _retryAt = MutableStateFlow<Long?>(null)
    val retryAt: StateFlow<Long?> = _retryAt.asStateFlow()
    private var retryTimer: Job? = null

    fun offersFor(error: SessionError): RouteOffers? {
        // A bound agent session has no continue-on-another-route; its recovery is
        // the session Retry (retryArmedTurn). Route offers are for a plain chat.
        if (_conversation.value?.mode == SessionMode.WORK) return null
        return routeOffers(
            reason = error.messageKey?.wire,
            retryAfter = error.retryAfter,
            nowSeconds = System.currentTimeMillis() / 1000,
            rows = _servers.value.map { RosterRow(it.id, it.kind.wire) },
            failed = _conversation.value?.serverId,
        )
    }

    fun retryLater(atSeconds: Long) {
        retryTimer?.cancel()
        _retryAt.value = atSeconds
        retryTimer =
            viewModelScope.launch {
                delay((atSeconds * 1000 - System.currentTimeMillis()).coerceAtLeast(0))
                retryTimer = null
                retryLastTurn()
            }
    }

    private fun cancelRetryLater() {
        retryTimer?.cancel()
        retryTimer = null
        _retryAt.value = null
    }

    fun armedRetryAt(error: SessionError): Long? {
        if (_conversation.value?.mode != SessionMode.WORK) return null
        val at = error.retryAfter ?: return null
        return at.takeIf { it > System.currentTimeMillis() / 1000 }
    }

    fun retryLaterArmed(atSeconds: Long) {
        retryTimer?.cancel()
        _retryAt.value = atSeconds
        retryTimer =
            viewModelScope.launch {
                delay((atSeconds * 1000 - System.currentTimeMillis()).coerceAtLeast(0))
                retryTimer = null
                retryArmedTurn()
            }
    }

    fun continueOn(serverId: String): Boolean {
        val conversation = _conversation.value
        val server = _servers.value.firstOrNull { it.id == serverId }
        val model = server?.defaultModel ?: server?.cachedModels?.firstOrNull()?.id
        if (isStreaming || conversation == null || server == null || model == null) return false
        cancelRetryLater()
        _movedNotice.value = null
        turn =
            viewModelScope.launch {
                try {
                    val messages = live.now().messages
                    val from = _servers.value.firstOrNull { it.id == conversation.serverId }?.name
                    val next =
                        routeContinuation(
                            messages.map { RecapTurn(it.role.name.lowercase(), it.text) },
                            from ?: _lastRoute.value ?: server.name,
                            effectiveSystemPrompt(conversation),
                        ) ?: return@launch
                    val moved = conversation.copy(serverId = server.id, modelId = model)
                    container.conversations.update(moved)
                    _conversation.value = moved
                    val prompt = messages[next.promptIndex.toInt()]
                    runChatTurn(
                        conversation = moved,
                        prompt = prompt.text,
                        messages = listOf(prompt),
                        supersedes = next.supersedes?.let { messages[it.toInt()].id },
                        systemPrompt = next.systemPrompt.ifBlank { null },
                    )
                } catch (cancelled: kotlinx.coroutines.CancellationException) {
                    throw cancelled
                } catch (failure: Exception) {
                    _refusal.value = container.appContext.getString(R.string.record_write_refused)
                }
            }
        turn?.invokeOnCompletion { drainFollowUps() }
        return true
    }

    private fun stampStart(
        start: MessageStart,
        server: String?,
        supersedes: String?,
    ): MessageStart {
        val served = server?.let { start.copy(server = it) } ?: start
        return if (supersedes != null && served.role == Role.ASSISTANT) served.copy(supersedes = supersedes) else served
    }

    private suspend fun runChatTurn(
        conversation: Conversation?,
        prompt: String,
        messages: List<TranscriptMessage>? = null,
        supersedes: String? = null,
        systemPrompt: String? = null,
    ) {
        val store = container.conversations
        cloudRefusal(conversation?.serverId)?.let {
            _refusal.value = it
            return
        }
        val history = messages ?: live.now().messages

        val carriedByMessage = container.attachments.forHistory(conversationId)
        val requestMessages =
            history
                .filter { it.role == Role.USER || it.role == Role.ASSISTANT }
                .map { message ->
                    val files = carriedByMessage[message.id].orEmpty()
                    ChatMessage(
                        message.role,
                        DocumentIngest.promptText(message.text, files),
                        files.filter { it.kind.isImagePart },
                    )
                }

        val request =
            ChatRequest(
                model = conversation?.modelId.orEmpty(),
                messages = requestMessages,
                systemPrompt = systemPrompt ?: effectiveSystemPrompt(conversation),
                reasoningEffort =
                    effectiveReasoningEffort(
                        conversation?.modelId.orEmpty(),
                        conversation?.reasoningEffort,
                    ),
            )

        val pinned =
            conversationPinsRoute(conversation?.serverId, conversation?.modelId)
        _lastAnswer.value = null
        _transport.value = null
        val route =
            ModelRouter.route(
                request = request,
                preference = container.settings.routing.value,
                engine = container.onDeviceEngine,
                servers = serversAllowedBy(container.settings.policy.value, _servers.value),
                automatic = automaticRoutingApplies(container.settings.automaticRouting.value, pinned),
                task = if (_researchOn.value) RouterTask.RESEARCH else classifyTask(prompt).task,
                rules = decodeRoutingRules(container.settings.routingRules.value),
                serverId = conversation?.serverId,
                model = conversation?.modelId,
                lastUsedModel = container.settings.lastUsedModel,
            )

        when (route) {
            is Route.OnDevice -> {
                container.settings.setLastUsedModel(route.engine.modelId)
                _lastRoute.value = route.server.name
                _movedNotice.value =
                    route.movedBecause?.let { movedSentence(it, route.server.name) }
                collectInto(
                    route.engine.stream(request.copy(model = route.engine.modelId)),
                    server = route.server.name,
                    supersedes = supersedes,
                    cloud = false,
                )
            }

            is Route.Server -> {
                container.settings.setLastUsedModel(route.model)
                _lastRoute.value = route.server.name
                _movedNotice.value =
                    route.movedBecause?.let { movedSentence(it, route.server.name) }
                val adapter =
                    container.servers.adapter(
                        route.server,
                        conversationId = conversationId,
                        onUpstreamAnswered = { answer -> _lastAnswer.value = answer },
                        onTransportStatus = { status -> _transport.value = status },
                    )
                collectInto(
                    adapter.stream(request.copy(model = route.model)),
                    server = route.server.name,
                    supersedes = supersedes,
                    cloud = route.server.kind.isCloud,
                )
            }

            is Route.Unroutable ->
                store.append(
                    conversationId,
                    listOf(
                        SessionEvent.Failure(unroutableError(route, conversation)),
                        SessionEvent.Done,
                    ),
                )
        }
    }

    private fun cloudRefusal(serverId: String?): String? {
        val policy = container.settings.policy.value
        val server = _servers.value.firstOrNull { it.id == serverId } ?: return null
        if (!cloudRefuses(policy, server)) return null
        return getApplication<Application>().getString(
            R.string.policy_cloud_send_refused,
            policy.setBy.orEmpty(),
            server.name,
        )
    }

    private fun unroutableError(
        route: Route.Unroutable,
        conversation: Conversation?,
    ): SessionError {
        val servers = _servers.value
        val noModelServer =
            if (route.reason == routingRefusalKey(RoutingRefusal.NO_SERVER) && servers.isNotEmpty()) {
                servers.firstOrNull { it.id == conversation?.serverId }
                    ?: ModelRouter.automaticRow(servers)
                    ?: servers.first()
            } else {
                null
            }
        if (noModelServer == null) {
            return route.error(unroutableMessage(route.reason))
        }
        return SessionError(
            code = ErrorCode.UNKNOWN,
            message =
                getApplication<Application>()
                    .getString(app.whelk.core.R.string.unroutable_no_model_known, noModelServer.name),
            underlying = "router: ${route.reason}",
            messageKey = ErrorReason.NO_MODEL_KNOWN,
            messageArgs = mapOf("server" to noModelServer.name),
        )
    }

    private suspend fun collectInto(
        events: kotlinx.coroutines.flow.Flow<SessionEvent>,
        server: String? = null,
        cloud: Boolean,
        supersedes: String? = null,
    ) {
        val store = container.conversations
        val batch = mutableListOf<SessionEvent>()
        var lastFlush = System.currentTimeMillis()
        var sawDone = false
        var streamingMessageId: String? = null

        try {
            events.collect { event ->
                val stamped =
                    if (event is SessionEvent.Start) {
                        SessionEvent.Start(stampStart(event.payload, server, supersedes))
                    } else {
                        event
                    }
                if (stamped is SessionEvent.Start && stamped.payload.role == Role.ASSISTANT) {
                    streamingMessageId = stamped.payload.messageId
                }
                if (stamped is SessionEvent.Done) sawDone = true
                appendCoalescing(batch, stamped)

                val now = System.currentTimeMillis()
                val terminal = stamped is SessionEvent.Done || stamped is SessionEvent.End
                if (terminal || now - lastFlush >= FLUSH_INTERVAL_MILLIS) {
                    pendingFlushes += SpeedTrace.begin(SpeedTrace.FLUSH_TO_FRAME)
                    store.append(conversationId, batch.toList())
                    batch.clear()
                    lastFlush = now
                }
            }
        } finally {
            withContext(NonCancellable) {
                val tail = batch.toMutableList()
                if (!sawDone) {
                    streamingMessageId?.let { id ->
                        tail += SessionEvent.End(MessageEnd(id, StopReason.CANCELLED))
                    }
                    tail += SessionEvent.Done
                }
                if (tail.isNotEmpty()) store.append(conversationId, tail)
            }
        }
        noteFirstAnswer(cloud)
    }

    private suspend fun noteFirstAnswer(cloud: Boolean) {
        val settings = container.settings
        val answer = live.readable().messages.lastOrNull { it.role == Role.ASSISTANT }
        FirstAnswer.toRecord(settings.firstAnswerMessageId.value, cloud, answer)?.let(settings::setFirstAnswerMessageId)
    }

    suspend fun attachmentBytes(attachmentId: String): ByteArray? = container.attachments.bytes(attachmentId)

    private fun reloadAttachments() {
        viewModelScope.launch {
            _attachments.value = container.attachments.forConversation(conversationId)
        }
    }

    suspend fun draftAttachments(): List<MessageAttachment> =
        container.attachments.forMessage(conversationId, DRAFT_MESSAGE_ID)

    fun saveDraft(text: String) {
        viewModelScope.launch { container.conversations.saveDraft(conversationId, text) }
    }

    fun saveDraftAttachments(attachments: List<MessageAttachment>) {
        viewModelScope.launch {
            container.attachments.replaceForMessage(conversationId, DRAFT_MESSAGE_ID, attachments)
        }
    }

    fun clearDraft() {
        viewModelScope.launch {
            container.conversations.saveDraft(conversationId, null)
            container.attachments.deleteForMessage(conversationId, DRAFT_MESSAGE_ID)
            _conversation.value = container.conversations.conversation(conversationId)
        }
    }

    val startingRung: ApprovalRung
        get() = policyCapsRung(container.settings.policy.value, startingRungFor(container.settings.approvals.value))

    val teamPolicy: StateFlow<TeamPolicy> = container.settings.policy

    val managedPolicy: StateFlow<TeamPolicy?> = container.settings.managedPolicy

    fun arm(
        server: ServerConfig,
        workspace: String,
        modelEndpoint: String,
        model: String,
        mcpServers: List<String> = emptyList(),
        policy: ApprovalRung? = null,
        git: HubGitSource? = null,
    ) {
        viewModelScope.launch {
            val adapter =
                WhelkHubAdapter(
                    context = container.appContext,
                    baseUrl = server.baseUrl,
                    bearerToken = hubBearer(server.id, container.secrets, container.settings),
                    member = container.secrets.apiKey(server.id),
                )
            val sessionId =
                runCatching {
                    adapter.createSession(
                        workspace,
                        modelEndpoint,
                        model,
                        effectiveSystemPrompt(_conversation.value),
                        path = server.kind.sessionPath,
                        mcpServers = mcpServers,
                        skills = sessionPrefs.getStringSet(skillsKey, emptySet()).orEmpty().toList(),
                        policy = policy,
                        git = git,
                    )
                }.getOrElse { failure ->
                    val context = getApplication<Application>()
                    val unreachable =
                        AgentUnreachableClassifier.classify(
                            failure,
                            server.baseUrl,
                            WhelkHubAdapter.MINT_TIMEOUT_SECONDS.toInt(),
                        )
                    val error =
                        when {
                            unreachable != null -> unreachable.sessionError(context, null)
                            failure is AdapterException &&
                                (failure.error as? AdapterError.Http)?.status in 200..299 ->
                                SessionError(
                                    code = ErrorCode.SERVER,
                                    message = context.getString(app.whelk.core.R.string.agent_arm_failed),
                                    underlying = failure.error.underlyingDescription,
                                    messageKey = ErrorReason.AGENT_ANSWERED_WITHOUT_SESSION,
                                )

                            failure is AdapterException ->
                                failure.error.sessionError(context, null)
                            else -> {
                                val copy = ArmFailureCopy.of(failure, server.baseUrl)
                                SessionError(
                                    code = ErrorCode.NETWORK,
                                    message =
                                        if (copy.arguments.isEmpty()) {
                                            context.getString(copy.resource)
                                        } else {
                                            context.getString(
                                                copy.resource,
                                                *copy.arguments.toTypedArray(),
                                            )
                                        },
                                    underlying = failure.toString(),
                                    messageKey = copy.reason,
                                    messageArgs = copy.reasonArguments.takeIf { it.isNotEmpty() },
                                )
                            }
                        }
                    commandNotice =
                        context.getString(
                            R.string.arm_failed_plain_chat,
                            server.name,
                            error.displayMessage(context.resources),
                        )
                    return@launch
                }

            val resolvedWorkspace = workspace.ifBlank { null }
            container.conversations.append(
                conversationId,
                listOf(
                    SessionEvent.Boundary(
                        AgentBoundary(
                            armed = true,
                            harness = server.kind.wire,
                            host = server.baseUrl,
                            workspace = resolvedWorkspace,
                            sessionId = sessionId,
                            seededFromTranscript = false,
                        ),
                    ),
                ),
                AgentBinding(
                    sessionId = sessionId,
                    harness = server.kind.wire,
                    host = server.baseUrl,
                    workspace = resolvedWorkspace,
                ),
            )

            // The row the agent thinks on, so the header can say Cloud when the
            // route leaves the device: the endpoint's own row, or the server's
            // when the session runs on its upstreams.
            val thinksOn =
                _servers.value
                    .firstOrNull { modelEndpoint.isNotBlank() && it.baseUrl.trimEnd('/') == modelEndpoint.trimEnd('/') }
                    ?.id ?: server.id
            val updated =
                _conversation.value?.copy(
                    serverId = thinksOn,
                    modelId = model.ifBlank { null },
                    agentSessionId = sessionId,
                    agentHarness = server.kind.wire,
                    agentHost = server.baseUrl,
                    agentWorkspace = resolvedWorkspace,
                    agentCursor = null,
                )
            updated?.let {
                container.conversations.update(it)
                _conversation.value = it
            }
            container.tails.release(conversationId)
            container.tails.attach(conversationId)

            applyPresetConnectors(adapter, sessionId)
            if (_memoryOn.value && connectorAllowed(MEMORY_CONNECTOR)) {
                runCatching { adapter.setConnector(sessionId, MEMORY_CONNECTOR, true) }
            }
        }
    }

    private fun connectorAllowed(id: String): Boolean = policyAllowsConnector(container.settings.policy.value, id)

    private suspend fun applyPresetConnectors(
        adapter: WhelkHubAdapter,
        sessionId: String,
    ) {
        val wanted =
            _conversation.value
                ?.presetConnectorIds
                .orEmpty()
                .filter(::connectorAllowed)
        if (wanted.isEmpty()) return
        val catalog = runCatching { adapter.connectors(sessionId) }.getOrNull() ?: return
        val turnOn =
            presetConnectorsToEnable(
                wanted,
                catalog.map {
                    PresetConnectorCandidate(
                        id = it.id,
                        badged = it.badged,
                        enabled = it.enabled,
                    )
                },
            )
        for (id in turnOn) {
            runCatching { adapter.setConnector(sessionId, id, true) }
        }
    }

    private fun readPresetIntent() {
        val wanted = _conversation.value?.presetConnectorIds.orEmpty()
        if (wanted.isEmpty()) {
            _presetLeftOff.value = emptySet()
            _presetNotOffered.value = emptyList()
            return
        }
        val catalog =
            _connectors.value.map {
                PresetConnectorCandidate(id = it.id, badged = it.badged, enabled = it.enabled)
            }
        _presetLeftOff.value = presetConnectorsLeftOff(wanted, catalog).toSet()
        _presetNotOffered.value = presetConnectorsNotOffered(wanted, catalog)
    }

    suspend fun mcpServers(server: ServerConfig): Result<List<WhelkHubAdapter.NamedMcpServer>> {
        if (server.kind != ServerKind.WHELK_DAEMON) return Result.success(emptyList())
        val adapter =
            WhelkHubAdapter(
                getApplication(),
                server.baseUrl,
                hubBearer(server.id, container.secrets, container.settings),
                container.secrets.apiKey(server.id),
            )
        return runCatching { adapter.mcpServers() }
    }

    suspend fun workspaces(server: ServerConfig): Result<List<WhelkHubAdapter.KnownWorkspace>> {
        if (server.kind != ServerKind.WHELK_DAEMON) return Result.success(emptyList())
        val adapter =
            WhelkHubAdapter(
                getApplication(),
                server.baseUrl,
                hubBearer(server.id, container.secrets, container.settings),
                container.secrets.apiKey(server.id),
            )
        return runCatching { adapter.workspaces() }
    }

    suspend fun armExposure(server: ServerConfig): ArmExposure? {
        if (server.kind != ServerKind.WHELK_DAEMON) return null
        val adapter =
            WhelkHubAdapter(
                getApplication(),
                server.baseUrl,
                hubBearer(server.id, container.secrets, container.settings),
                container.secrets.apiKey(server.id),
            )
        val catalog = runCatching { adapter.catalog() }.getOrNull() ?: return null
        return uniffi.whelk_core.armExposure(
            catalog.map {
                PricedConnector(
                    id = it.id,
                    displayName = it.displayName,
                    costMicros = it.costMicros?.toULong(),
                )
            },
            catalog.map { it.id },
            0uL,
        )
    }

    suspend fun mentionCandidates(prefix: String): WhelkHubAdapter.MentionCandidates? {
        val held = container.mentionGrants.grants()
        val names = held.map { it.name }
        val named = mentionGrantNamed(prefix, names)
        if (named != null) {
            val grant = held.first { it.name == named }
            val under = mentionUnderGrant(prefix, named)
            val offered = listGrantedTree(grant, under)
            return WhelkHubAdapter.MentionCandidates(
                candidates = offered.map { "${'$'}{grant.name}/${'$'}it" },
                total = offered.size,
            )
        }
        val conversation = _conversation.value
        if (conversation == null) {
            val matching = names.filter { mentionNameMatches(it, prefix) }.map { "${'$'}it/" }
            return if (matching.isEmpty()) {
                null
            } else {
                WhelkHubAdapter.MentionCandidates(matching, matching.size)
            }
        }
        if (conversation.agentHarness != ServerKind.WHELK_DAEMON.wire) return null
        val sessionId = conversation.agentSessionId ?: return null
        val adapter = hub() ?: return null
        return runCatching { adapter.mentionCandidates(sessionId, prefix) }.getOrNull()
    }

    private fun listGrantedTree(
        grant: MentionGrant,
        prefix: String,
    ): List<String> {
        val tree =
            runCatching { android.net.Uri.parse(grant.token) }.getOrNull() ?: return emptyList()
        val rootId =
            runCatching { android.provider.DocumentsContract.getTreeDocumentId(tree) }.getOrNull()
                ?: return emptyList()
        val cut = prefix.lastIndexOf('/')
        val directory = if (cut < 0) "" else prefix.substring(0, cut)
        val needle = if (cut < 0) prefix else prefix.substring(cut + 1)

        var currentId = rootId
        for (segment in directory.split('/').filter { it.isNotEmpty() }) {
            currentId = childOf(tree, currentId, segment) ?: return emptyList()
        }

        val found = mutableListOf<String>()
        val children =
            android.provider.DocumentsContract.buildChildDocumentsUriUsingTree(tree, currentId)
        getApplication<Application>()
            .contentResolver
            .query(
                children,
                arrayOf(
                    android.provider.DocumentsContract.Document.COLUMN_DISPLAY_NAME,
                    android.provider.DocumentsContract.Document.COLUMN_MIME_TYPE,
                ),
                null,
                null,
                null,
            )?.use { cursor ->
                while (cursor.moveToNext()) {
                    val name = cursor.getString(0)
                    if (!mentionWalksInto(name)) continue
                    if (!mentionNameMatches(name, needle)) continue
                    val isDirectory =
                        cursor.getString(1) ==
                            android.provider.DocumentsContract.Document.MIME_TYPE_DIR
                    val shown = if (directory.isEmpty()) name else "${'$'}directory/${'$'}name"
                    found.add(if (isDirectory) "${'$'}shown/" else shown)
                }
            }
        found.sort()
        return found.take(mentionMaxCandidates().toInt())
    }

    private fun readGrantedTree(
        grant: MentionGrant,
        under: String,
    ): Pair<List<ReadFile>, Boolean> {
        val context = getApplication<Application>()
        val tree =
            runCatching { android.net.Uri.parse(grant.token) }.getOrNull()
                ?: return emptyList<ReadFile>() to false
        val rootId =
            runCatching { android.provider.DocumentsContract.getTreeDocumentId(tree) }.getOrNull()
                ?: return emptyList<ReadFile>() to false

        var currentId = rootId
        val wanted = under.split('/').filter { it.isNotEmpty() }
        for (segment in wanted) {
            val next = childOf(tree, currentId, segment) ?: return emptyList<ReadFile>() to false
            currentId = next
        }

        val found = mutableListOf<ReadFile>()
        var excluded = false
        collectTree(tree, currentId, "", found, { excluded = true })
        found.sortBy { it.path }
        return found to excluded
    }

    private fun childOf(
        tree: android.net.Uri,
        parentId: String,
        name: String,
    ): String? {
        val children =
            android.provider.DocumentsContract.buildChildDocumentsUriUsingTree(tree, parentId)
        getApplication<Application>()
            .contentResolver
            .query(
                children,
                arrayOf(
                    android.provider.DocumentsContract.Document.COLUMN_DOCUMENT_ID,
                    android.provider.DocumentsContract.Document.COLUMN_DISPLAY_NAME,
                ),
                null,
                null,
                null,
            )?.use { cursor ->
                while (cursor.moveToNext()) {
                    if (cursor.getString(1) == name) return cursor.getString(0)
                }
            }
        return null
    }

    private fun collectTree(
        tree: android.net.Uri,
        documentId: String,
        prefix: String,
        out: MutableList<ReadFile>,
        onExcluded: () -> Unit,
    ) {
        if (out.size > mentionMaxFiles().toInt()) return
        val resolver = getApplication<Application>().contentResolver
        val children =
            android.provider.DocumentsContract.buildChildDocumentsUriUsingTree(tree, documentId)
        resolver
            .query(
                children,
                arrayOf(
                    android.provider.DocumentsContract.Document.COLUMN_DOCUMENT_ID,
                    android.provider.DocumentsContract.Document.COLUMN_DISPLAY_NAME,
                    android.provider.DocumentsContract.Document.COLUMN_MIME_TYPE,
                ),
                null,
                null,
                null,
            )?.use { cursor ->
                while (cursor.moveToNext()) {
                    if (out.size > mentionMaxFiles().toInt()) return
                    val childId = cursor.getString(0)
                    val name = cursor.getString(1)
                    val mime = cursor.getString(2)
                    val isDirectory =
                        mime == android.provider.DocumentsContract.Document.MIME_TYPE_DIR
                    val relative = if (prefix.isEmpty()) name else "$prefix/$name"
                    if (isDirectory) {
                        if (!mentionWalksInto(name)) {
                            onExcluded()
                            continue
                        }
                        collectTree(tree, childId, relative, out, onExcluded)
                        continue
                    }
                    val child =
                        android.provider.DocumentsContract.buildDocumentUriUsingTree(tree, childId)
                    val bytes =
                        runCatching {
                            resolver.openInputStream(child)?.use { stream ->
                                val cap = mentionMaxBytes().toInt()
                                val buffer = ByteArray(cap)
                                val read = stream.read(buffer)
                                if (read <= 0) ByteArray(0) else buffer.copyOf(read)
                            }
                        }.getOrNull() ?: continue
                    val binary = mentionIsBinary(bytes.take(mentionSniffBytes().toInt()).toByteArray())
                    out.add(
                        ReadFile(
                            path = relative,
                            text = if (binary) "" else bytes.toString(Charsets.UTF_8),
                            binary = binary,
                        ),
                    )
                }
            }
    }

    private suspend fun resolveMentions(text: String): List<ContextSnapshot> {
        val mentions = parseMentions(text)
        if (mentions.isEmpty()) return emptyList()
        val held = container.mentionGrants.grants()
        val names = held.map { it.name }
        val found = mutableListOf<ContextSnapshot>()
        for (mention in mentions) {
            val target = mention.target
            if (target.isEmpty()) continue
            val named = mentionGrantNamed(target, names) ?: continue
            val grant = held.firstOrNull { it.name == named } ?: continue
            val under = mentionUnderGrant(target, named)
            val (files, excluded) = readGrantedTree(grant, under)
            val json =
                mentionSnapshotFromFiles(
                    messageId = "",
                    mention = target,
                    root = grant.name,
                    excludedAny = excluded,
                    files = files,
                )
            if (json.isEmpty()) continue
            val decoded =
                runCatching { WhelkJson.decodeFromString(ContextSnapshot.serializer(), json) }
                    .getOrNull()
                    ?: continue
            found.add(decoded.copy(mention = target))
        }
        return found
    }

    fun disarm() {
        viewModelScope.launch {
            val streaming = live.readable().isStreaming
            if (turn?.isActive == true || (streaming && container.tails.isReading(conversationId))) {
                _refusal.value =
                    getApplication<Application>().getString(R.string.disarm_turn_in_progress)
                return@launch
            }
            container.tails.detach(conversationId)
            container.conversations.append(
                conversationId,
                listOf(
                    SessionEvent.Boundary(
                        AgentBoundary(armed = false, seededFromTranscript = false),
                    ),
                ),
                AgentBinding(sessionId = null, harness = null, host = null, workspace = null),
            )
            _conversation.value =
                _conversation.value?.copy(
                    agentSessionId = null,
                    agentHarness = null,
                    agentHost = null,
                    agentWorkspace = null,
                    agentCursor = null,
                )
        }
    }

    private val answerState = PermissionAnswerState()

    val committedOption: StateFlow<PermissionOption?> = answerState.committed

    fun answerPermission(
        requestId: String,
        option: PermissionOption,
    ) {
        val conversation = _conversation.value ?: return
        if (conversation.mode != SessionMode.WORK) return
        if (!answerState.commit(option)) return
        viewModelScope.launch {
            container.answerParkedPermission(conversation, requestId, option.id)
            answerState.restore()
        }
    }

    fun loadCheckpoints() {
        _rewindNotice.value = null
        val sessionId = _conversation.value?.agentSessionId
        val adapter = if (sessionId == null) null else hub()
        if (sessionId == null || adapter == null) {
            _checkpoints.value = emptyList()
            _checkpointsFailed.value = true
            return
        }
        viewModelScope.launch {
            runCatching { adapter.checkpoints(sessionId) }
                .onSuccess {
                    _checkpoints.value = it
                    _checkpointsFailed.value = false
                }.onFailure {
                    _checkpoints.value = emptyList()
                    _checkpointsFailed.value = true
                }
        }
    }

    fun rewind(index: Int) {
        val sessionId = _conversation.value?.agentSessionId ?: return
        val adapter = hub() ?: return
        viewModelScope.launch {
            val context = getApplication<Application>()
            _rewindNotice.value =
                runCatching {
                    adapter.rewind(sessionId, index)
                    context.getString(R.string.rewind_done)
                }.getOrElse { failure ->
                    (failure as? AdapterException)?.error?.userMessage(context)
                        ?: context.getString(R.string.rewind_failed, failure.message.orEmpty())
                }
        }
    }

    fun loadConnectors() {
        val sessionId = _conversation.value?.agentSessionId
        if (sessionId == null) {
            loadServerCatalog()
            return
        }
        _connectorsReadOnly.value = false
        val adapter = hub()
        if (adapter == null) {
            _connectors.value = emptyList()
            _connectorsFailed.value = true
            return
        }
        viewModelScope.launch {
            runCatching { adapter.connectors(sessionId) }
                .onSuccess { catalog ->
                    _connectors.value = allowedConnectors(container.settings.policy.value, catalog)
                    _connectorsFailed.value = false
                    readPresetIntent()
                }.onFailure {
                    _connectors.value = emptyList()
                    _connectorsFailed.value = true
                }
            _brought.value =
                runCatching { adapter.broughtConnectors() }
                    .getOrElse {
                        WhelkHubAdapter.BroughtConnectors(
                            gatewayEnabled = false,
                            brought = emptyList(),
                        )
                    }
            _sessionMcpServers.value =
                runCatching { adapter.mcpServers() }.getOrDefault(emptyList())
        }
    }

    private fun loadServerCatalog() {
        val adapter = catalogHub()
        if (adapter == null) {
            _connectors.value = emptyList()
            _connectorsFailed.value = true
            _connectorsReadOnly.value = false
            _sessionMcpServers.value = emptyList()
            return
        }
        _connectorsReadOnly.value = true
        _brought.value =
            WhelkHubAdapter.BroughtConnectors(gatewayEnabled = false, brought = emptyList())
        viewModelScope.launch {
            _sessionMcpServers.value =
                runCatching { adapter.mcpServers() }.getOrDefault(emptyList())
            runCatching { adapter.catalog() }
                .onSuccess { catalog ->
                    _connectors.value = allowedConnectors(container.settings.policy.value, catalog)
                    _connectorsFailed.value = false
                    readPresetIntent()
                }.onFailure {
                    _connectors.value = emptyList()
                    _connectorsFailed.value = true
                }
        }
    }

    fun setConnector(
        id: String,
        enabled: Boolean,
    ) {
        if (enabled && !connectorAllowed(id)) return
        val sessionId = _conversation.value?.agentSessionId ?: return
        val adapter = hub() ?: return
        setConnectorLocally(id, enabled)
        viewModelScope.launch {
            runCatching { adapter.setConnector(sessionId, id, enabled) }
                .onFailure {
                    setConnectorLocally(id, !enabled)
                    _connectorError.value =
                        getApplication<Application>().getString(
                            if (enabled) {
                                app.whelk.R.string.connector_toggle_failed_on
                            } else {
                                app.whelk.R.string.connector_toggle_failed_off
                            },
                        )
                }
        }
    }

    fun enableConnectorAndRetry(id: String) {
        if (!connectorAllowed(id)) return
        val sessionId = _conversation.value?.agentSessionId ?: return
        val adapter = hub() ?: return
        setConnectorLocally(id, true)
        viewModelScope.launch {
            runCatching { adapter.setConnector(sessionId, id, true) }
                .onSuccess { retryArmedTurn() }
                .onFailure {
                    setConnectorLocally(id, false)
                    _connectorError.value =
                        getApplication<Application>().getString(app.whelk.R.string.connector_toggle_failed_on)
                }
        }
    }

    fun setConnectorAccess(
        id: String,
        access: String,
    ) {
        val armedHost = _conversation.value?.agentHost.takeUnless { _connectorsReadOnly.value }
        val server = grantServer(armedHost, _servers.value) ?: return
        val adapter =
            WhelkHubAdapter(
                context = container.appContext,
                baseUrl = server.baseUrl,
                bearerToken = hubBearer(server.id, container.secrets, container.settings),
                member = container.secrets.apiKey(server.id),
            )
        viewModelScope.launch {
            runCatching { adapter.setConnectorAccess(id, access) }
                .onSuccess {
                    _connectors.value =
                        _connectors.value.map { if (it.id == id) it.copy(access = access) else it }
                }.onFailure { failure ->
                    val context = getApplication<Application>()
                    _connectorError.value =
                        (failure as? app.whelk.core.adapter.AdapterException)?.error?.userMessage(context)
                            ?: context.getString(app.whelk.R.string.connector_access_failed)
                }
        }
    }

    fun loadConnectorAuthUrl(id: String) {
        val adapter = hub() ?: return
        viewModelScope.launch {
            runCatching { adapter.connectorAuthUrl(id) }
                .onSuccess { _connectorAuthUrl.value = it }
                .onFailure {
                    _connectorError.value =
                        getApplication<Application>().getString(
                            app.whelk.R.string.connector_auth_url_failed,
                        )
                }
        }
    }

    fun clearConnectorAuthUrl() {
        _connectorAuthUrl.value = null
    }

    fun clearConnectorError() {
        _connectorError.value = null
    }

    fun loadPluginStore() {
        val adapter = catalogHub()
        if (adapter == null) {
            _plugins.value = emptyList()
            _pluginsFailed.value = true
            return
        }
        viewModelScope.launch {
            runCatching { adapter.pluginCatalog() }
                .onSuccess {
                    _plugins.value = it
                    _pluginsFailed.value = false
                }.onFailure {
                    _plugins.value = emptyList()
                    _pluginsFailed.value = true
                }
        }
    }

    fun installPlugin(id: String) = changePlugin(id, R.string.plugin_install_failed) { it.installPlugin(id) }

    fun uninstallPlugin(id: String) = changePlugin(id, R.string.plugin_remove_failed) { it.uninstallPlugin(id) }

    private fun changePlugin(
        id: String,
        failed: Int,
        work: suspend (WhelkHubAdapter) -> List<WhelkHubAdapter.PluginRow>,
    ) {
        val adapter = catalogHub() ?: return
        _pluginBusy.value = _pluginBusy.value + id
        viewModelScope.launch {
            runCatching { work(adapter) }
                .onSuccess { _plugins.value = it }
                .onFailure { failure ->
                    val context = getApplication<Application>()
                    _pluginError.value =
                        (failure as? app.whelk.core.adapter.AdapterException)?.error?.userMessage(context)
                            ?: context.getString(failed)
                }
            _pluginBusy.value = _pluginBusy.value - id
        }
    }

    fun clearPluginError() {
        _pluginError.value = null
    }

    private fun setConnectorLocally(
        id: String,
        enabled: Boolean,
    ) {
        _connectors.value =
            _connectors.value.map { if (it.id == id) it.copy(enabled = enabled) else it }
        readPresetIntent()
    }

    private fun unroutable(detail: String) =
        listOf(
            SessionEvent.Failure(
                SessionError(
                    code = ErrorCode.UNKNOWN,
                    message = getApplication<Application>().getString(app.whelk.core.R.string.agent_missing_backend),
                    underlying = detail,
                    messageKey = ErrorReason.AGENT_MISSING_BACKEND,
                ),
            ),
            SessionEvent.Done,
        )

    fun stop() {
        turn?.cancel()
        turn = null

        val sessionId = _conversation.value?.agentSessionId ?: return
        val adapter = hub() ?: return
        viewModelScope.launch {
            runCatching { adapter.abort(sessionId) }
        }
    }

    fun updateConversationSettings(
        serverId: String?,
        modelId: String?,
        reasoningEffort: String?,
        systemPrompt: String?,
    ) {
        viewModelScope.launch {
            val updated =
                _conversation.value?.copy(
                    serverId = serverId,
                    modelId = modelId,
                    reasoningEffort = reasoningEffort,
                    systemPrompt = systemPrompt?.trim()?.takeIf { it.isNotEmpty() },
                ) ?: return@launch
            container.conversations.update(updated)
            _conversation.value = updated
        }
    }

    fun refreshModels(server: ServerConfig) {
        viewModelScope.launch {
            runCatching { container.servers.refreshModels(server) }
        }
    }

    private fun unroutableMessage(reason: String): String {
        val strings = getApplication<Application>()
        return when (reason) {
            routingRefusalKey(RoutingRefusal.NO_SERVER) ->
                strings.getString(app.whelk.core.R.string.unroutable_no_server)

            routingRefusalKey(RoutingRefusal.ON_DEVICE_UNSUPPORTED) ->
                strings.getString(app.whelk.core.R.string.unroutable_on_device_unavailable)

            routingRefusalKey(RoutingRefusal.ON_DEVICE_NOT_DOWNLOADED) ->
                strings.getString(app.whelk.core.R.string.unroutable_on_device_not_downloaded)

            routingRefusalKey(RoutingRefusal.ON_DEVICE_TOO_LONG) ->
                strings.getString(app.whelk.core.R.string.unroutable_on_device_too_long)

            else -> strings.getString(app.whelk.core.R.string.unroutable_unknown)
        }
    }

    private fun appendCoalescing(
        batch: MutableList<SessionEvent>,
        event: SessionEvent,
    ) {
        val previous = batch.lastOrNull()
        if (event is SessionEvent.Delta &&
            previous is SessionEvent.Delta &&
            previous.payload.messageId == event.payload.messageId &&
            previous.payload.channel == event.payload.channel
        ) {
            batch[batch.lastIndex] =
                SessionEvent.Delta(
                    previous.payload.copy(text = previous.payload.text + event.payload.text),
                )
            return
        }
        batch += event
    }

    suspend fun summarizeMeeting(rawTranscript: String): MeetingNotes {
        val raw = rawTranscript.trim()
        if (raw.isEmpty()) return MeetingNotes(text = "", summarized = false)
        val notes = runCatching { notesFor(raw) }.getOrNull()
        return MeetingNotes(
            text = meetingSeed(notes, raw),
            summarized = notes != null,
        )
    }

    private class MeetingSummaryFailed(
        message: String?,
    ) : Exception(message)

    data class MeetingNotes(
        val text: String,
        val summarized: Boolean,
    )

    private suspend fun notesFor(raw: String): String? {
        val conversation = _conversation.value
        val server =
            _servers.value.firstOrNull { it.id == conversation?.serverId }
                ?: ModelRouter.automaticRow(
                    _servers.value.usableChatBackends(container.secrets, container.settings),
                )
                ?: return null
        val model =
            conversation?.modelId ?: server.defaultModel
                ?: server.cachedModels?.firstOrNull()?.id
                ?: return null
        val request =
            ChatRequest(
                model = model,
                messages = listOf(ChatMessage(role = Role.USER, content = raw)),
                systemPrompt = meetingSystemPrompt(),
            )
        val collected = StringBuilder()
        container.servers.adapter(server).stream(request).collect { event ->
            when (event) {
                is SessionEvent.Delta ->
                    if (event.payload.channel == Channel.TEXT) {
                        collected.append(event.payload.text)
                    }

                is SessionEvent.Failure -> throw MeetingSummaryFailed(event.payload.message)
                else -> Unit
            }
        }
        return collected.toString().trim().ifEmpty { null }
    }

    private companion object {
        const val FLUSH_INTERVAL_MILLIS = 32L
        const val MEMORY_CONNECTOR = "memory"
    }
}

internal fun systemPromptParts(
    conversation: String?,
    appDefault: String,
    project: Project?,
    files: List<ProjectFile>,
): SystemPromptParts =
    SystemPromptParts(
        conversation = conversation,
        appDefault = appDefault,
        project = project?.systemPrompt,
        files = files.map { PinnedFile(it.filename, it.content) },
    )

internal fun selectCatalogServer(servers: List<ServerConfig>): ServerConfig? =
    servers.firstOrNull { it.kind == ServerKind.WHELK_DAEMON }

internal fun grantServer(
    armedHost: String?,
    servers: List<ServerConfig>,
): ServerConfig? =
    if (armedHost == null) {
        selectCatalogServer(servers)
    } else {
        servers.firstOrNull { it.baseUrl == armedHost && it.kind.isAgentBackend }
    }

internal const val NEW_CHAT_TITLE = "New chat"
