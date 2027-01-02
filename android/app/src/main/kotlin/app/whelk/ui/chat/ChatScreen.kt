package app.whelk.ui.chat

import android.Manifest
import android.content.Intent
import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.annotation.StringRes
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.KeyboardArrowDown
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.minimumInteractiveComponentSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.RectangleShape
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.input.nestedscroll.NestedScrollConnection
import androidx.compose.ui.input.nestedscroll.NestedScrollSource
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.boundsInWindow
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import app.whelk.R
import app.whelk.core.adapter.MessageAttachment
import app.whelk.core.adapter.ModelExposure
import app.whelk.core.adapter.TransportStatus
import app.whelk.core.adapter.WhelkHubAdapter
import app.whelk.core.event.QueuedPrompt
import app.whelk.core.event.QueuedPromptState
import app.whelk.core.event.TranscriptState
import app.whelk.core.event.VerdictKind
import app.whelk.core.storage.Conversation
import app.whelk.core.storage.ServerConfig
import app.whelk.core.storage.ServerKind
import app.whelk.ui.ConnectorsScreen
import app.whelk.ui.DocumentCard
import app.whelk.ui.DocumentReaderDialog
import app.whelk.ui.PaneChrome
import app.whelk.ui.PluginStoreScreen
import app.whelk.ui.TAG_SEND_ACCENT
import app.whelk.ui.TAG_SEND_QUIET
import app.whelk.ui.components.AccentButton
import app.whelk.ui.components.HairlineDivider
import app.whelk.ui.components.LedgerLabel
import app.whelk.ui.components.OutlineButton
import app.whelk.ui.components.SealPill
import app.whelk.ui.components.TextLink
import app.whelk.ui.components.Tuck
import app.whelk.ui.documentCards
import app.whelk.ui.paneCloseTag
import app.whelk.ui.rememberHaptics
import app.whelk.ui.theme.WhelkSpacing
import app.whelk.ui.theme.WhelkTheme
import app.whelk.voice.MeetingRecorder
import app.whelk.voice.VoiceSpeaker
import app.whelk.voice.VoiceTranscriber
import app.whelk.whelk
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import uniffi.whelk_core.ConversationBanner
import uniffi.whelk_core.ReasoningEffort
import uniffi.whelk_core.SessionMode
import uniffi.whelk_core.applyMention
import uniffi.whelk_core.conversationBanner
import uniffi.whelk_core.effectiveReasoningEffort
import uniffi.whelk_core.mentionBeingTyped
import uniffi.whelk_core.transcriptRestsAtEnd
import uniffi.whelk_core.transcriptScrollsToEnd
import app.whelk.core.event.Role as MessageRole

internal fun composerInitialText(
    draft: String?,
    current: String,
    initialStarter: String?,
): String {
    val base = draft ?: current
    return if (base.isEmpty() && !initialStarter.isNullOrEmpty()) initialStarter else base
}

@Composable
fun ChatScreen(
    viewModel: ChatViewModel,
    onBack: (() -> Unit)?,
    modifier: Modifier = Modifier,
    initialRefused: Int = 0,
    initialStarter: String? = null,
    onOpenConversation: (String) -> Unit = {},
    pane: PaneChrome? = null,
    onAddServer: () -> Unit = {},
    onOpenSettings: () -> Unit = {},
) {
    val opened by viewModel.transcript.collectAsStateWithLifecycle()
    val transcript by remember { derivedStateOf { opened ?: NOT_OPENED } }
    SideEffect { opened?.let(viewModel::transcriptDrawn) }
    val firstAnswerMessageId by viewModel.firstAnswerMessageId.collectAsStateWithLifecycle()
    val sentAttachments by viewModel.attachments.collectAsStateWithLifecycle()
    val sendingFollowUp by viewModel.sendingFollowUp.collectAsStateWithLifecycle()
    LaunchedEffect(transcript.isStreaming, transcript.phase, transcript.queuedPrompts) {
        viewModel.drainFollowUps()
    }
    val conversation by viewModel.conversation.collectAsStateWithLifecycle()
    val committedOption by viewModel.committedOption.collectAsStateWithLifecycle()
    val answeredBy by viewModel.lastRoute.collectAsStateWithLifecycle()
    val lastAnswer by viewModel.lastAnswer.collectAsStateWithLifecycle()
    val refusal by viewModel.refusal.collectAsStateWithLifecycle()
    val sealWarning by viewModel.sealWarning.collectAsStateWithLifecycle()
    val movedNotice by viewModel.movedNotice.collectAsStateWithLifecycle()
    val transport by viewModel.transport.collectAsStateWithLifecycle()
    val tailWait by viewModel.tailWait.collectAsStateWithLifecycle()
    val servers by viewModel.servers.collectAsStateWithLifecycle()
    val researchOn by viewModel.researchOn.collectAsStateWithLifecycle()
    val memoryOn by viewModel.memoryOn.collectAsStateWithLifecycle()
    val retryAt by viewModel.retryAt.collectAsStateWithLifecycle()
    val connectors by viewModel.connectors.collectAsStateWithLifecycle()
    val devicesState by viewModel.devices.collectAsStateWithLifecycle()
    val skillsState by viewModel.skills.collectAsStateWithLifecycle()
    val enabledSkills by viewModel.enabledSkills.collectAsStateWithLifecycle()
    val sessionMcpServers by viewModel.sessionMcpServers.collectAsStateWithLifecycle()
    val brought by viewModel.brought.collectAsStateWithLifecycle()
    val connectorsFailed by viewModel.connectorsFailed.collectAsStateWithLifecycle()
    val connectorsReadOnly by viewModel.connectorsReadOnly.collectAsStateWithLifecycle()
    val teamPolicy by viewModel.teamPolicy.collectAsStateWithLifecycle()
    val managedPolicy by viewModel.managedPolicy.collectAsStateWithLifecycle()
    val presetLeftOff by viewModel.presetLeftOff.collectAsStateWithLifecycle()
    val presetNotOffered by viewModel.presetNotOffered.collectAsStateWithLifecycle()
    val connectorError by viewModel.connectorError.collectAsStateWithLifecycle()
    val connectorAuthUrl by viewModel.connectorAuthUrl.collectAsStateWithLifecycle()
    val plugins by viewModel.plugins.collectAsStateWithLifecycle()
    val pluginsFailed by viewModel.pluginsFailed.collectAsStateWithLifecycle()
    val pluginBusy by viewModel.pluginBusy.collectAsStateWithLifecycle()
    val pluginError by viewModel.pluginError.collectAsStateWithLifecycle()
    val checkpoints by viewModel.checkpoints.collectAsStateWithLifecycle()
    val checkpointsFailed by viewModel.checkpointsFailed.collectAsStateWithLifecycle()
    val rewindNotice by viewModel.rewindNotice.collectAsStateWithLifecycle()
    var field by
        rememberSaveable(conversation?.id, stateSaver = TextFieldValue.Saver) {
            mutableStateOf(TextFieldValue(""))
        }
    val draft = field.text
    var mentionCandidates by
        remember { mutableStateOf<WhelkHubAdapter.MentionCandidates?>(null) }
    var mentionSelection by remember { mutableStateOf(0) }
    var showArmSheet by remember { mutableStateOf(false) }
    var showCouncilSheet by remember { mutableStateOf(false) }
    var correcting by remember { mutableStateOf<String?>(null) }
    var correction by remember { mutableStateOf("") }
    var showDiff by remember { mutableStateOf(false) }
    var reading by remember { mutableStateOf<String?>(null) }
    var documents by remember { mutableStateOf<List<uniffi.whelk_core.DocumentArtifact>>(emptyList()) }
    LaunchedEffect(reading, transcript) {
        if (reading != null) documents = viewModel.documents()
    }
    reading?.let { id ->
        documents.firstOrNull { it.documentId == id }?.let { DocumentReaderDialog(it) { reading = null } }
    }
    var showConnectors by remember { mutableStateOf(false) }
    var showDevices by remember { mutableStateOf(false) }
    var showSkills by remember { mutableStateOf(false) }
    var showPluginStore by remember { mutableStateOf(false) }
    var showRewind by remember { mutableStateOf(false) }
    var showConversationSettings by remember { mutableStateOf(false) }
    var showAddToSession by remember { mutableStateOf(false) }
    var attachments by remember { mutableStateOf<List<MessageAttachment>>(emptyList()) }
    val context = LocalContext.current
    val hapticsEnabled by context.whelk.settings.haptics
        .collectAsStateWithLifecycle()
    val readAloud by context.whelk.settings.readAloud
        .collectAsStateWithLifecycle()
    val haptics = rememberHaptics(hapticsEnabled)

    val scope = rememberCoroutineScope()
    var imageServer by remember { mutableStateOf(viewModel.imageServerUrl) }
    LifecycleEventEffect(Lifecycle.Event.ON_RESUME) {
        imageServer = viewModel.imageServerUrl
        app.whelk.push.ForegroundConversation.resumed = viewModel.conversationId
        app.whelk.push.WakeNotification
            .cancelParked(context, viewModel.conversationId)
    }
    LifecycleEventEffect(Lifecycle.Event.ON_PAUSE) {
        if (app.whelk.push.ForegroundConversation.resumed == viewModel.conversationId) {
            app.whelk.push.ForegroundConversation.resumed = null
        }
    }
    var generatingImage by remember { mutableStateOf(false) }
    var imageNotice by remember { mutableStateOf<String?>(null) }
    DisposableEffect(viewModel) {
        viewModel.onCommandAccepted = { field = TextFieldValue("") }
        onDispose { viewModel.onCommandAccepted = {} }
    }
    val voice = remember { VoiceTranscriber(context) }
    val speaker = remember { VoiceSpeaker(context) }
    var speakingTurn by remember { mutableStateOf(false) }
    val meeting = remember { MeetingRecorder(context) }
    var summarizingMeeting by remember { mutableStateOf(false) }
    var meetingNotice by remember { mutableStateOf<String?>(null) }
    val summaryFailedLabel = stringResource(R.string.meeting_not_summarized)
    DisposableEffect(Unit) {
        onDispose {
            voice.release()
            meeting.release()
            speaker.release()
        }
    }
    val folderPicker =
        rememberLauncherForActivityResult(ActivityResultContracts.OpenDocumentTree()) { tree ->
            viewModel.folderPicked(tree)
        }
    LaunchedEffect(viewModel.wantsFolderPicker) {
        if (viewModel.wantsFolderPicker) {
            viewModel.folderPickerShown()
            folderPicker.launch(null)
        }
    }
    var followSendFrom by remember(conversation?.id) { mutableStateOf<Int?>(null) }
    val overlayConsent =
        rememberLauncherForActivityResult(ActivityResultContracts.StartActivityForResult()) { answer ->
            viewModel.overlayConsentAnswered(answer.resultCode == android.app.Activity.RESULT_OK)
        }
    LaunchedEffect(viewModel.overlayConsentWanted) {
        viewModel.overlayConsentWanted?.let { overlayConsent.launch(it) }
    }

    val microphone =
        rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
            if (granted) {
                voice.start { heard ->
                    field = TextFieldValue(heard, TextRange(heard.length))
                    speakingTurn = viewModel.send(heard, attachments)
                    if (speakingTurn) {
                        followSendFrom = transcript.messages.size
                        haptics.lightTap()
                        field = TextFieldValue("")
                        attachments = emptyList()
                        viewModel.clearDraft()
                    }
                }
            }
        }

    val meetingMicrophone =
        rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
            if (granted) meeting.start()
        }

    var refused by remember { mutableIntStateOf(initialRefused) }
    var refusedForCap by remember { mutableIntStateOf(0) }
    val takeAttachments: (List<Uri>) -> Unit = { uris ->
        scope.launch {
            val room = (MAX_ATTACHMENTS_PER_TURN - attachments.size).coerceAtLeast(0)
            val read = uris.take(room).map { readAttachment(context, it) }
            attachments = attachments + read.filterNotNull()
            refusedForCap = (uris.size - room).coerceAtLeast(0)
            viewModel.saveDraftAttachments(attachments)
            refused = read.count { it == null }
        }
    }
    val pickFiles =
        rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments(), takeAttachments)
    var cameraUri by remember { mutableStateOf<Uri?>(null) }
    val takePhoto =
        rememberLauncherForActivityResult(ActivityResultContracts.TakePicture()) { taken ->
            val uri = cameraUri
            cameraUri = null
            if (taken && uri != null) {
                scope.launch {
                    if (attachments.size < MAX_ATTACHMENTS_PER_TURN) {
                        readAttachment(context, uri)?.let { attachment ->
                            attachments = attachments + attachment
                            viewModel.saveDraftAttachments(attachments)
                        }
                    }
                }
            }
        }
    val listState = rememberLazyListState()
    val focus = remember { FocusRequester() }
    val focusManager = LocalFocusManager.current
    val dismissKeyboardOnScroll =
        remember(focusManager) {
            object : NestedScrollConnection {
                override fun onPreScroll(
                    available: Offset,
                    source: NestedScrollSource,
                ): Offset {
                    if (available.y != 0f) focusManager.clearFocus()
                    return Offset.Zero
                }
            }
        }

    LaunchedEffect(Unit) { runCatching { focus.requestFocus() } }

    var restored by remember { mutableStateOf(false) }
    var draftLoaded by rememberSaveable(conversation?.id) { mutableStateOf(false) }
    val draftRef = remember { androidx.compose.runtime.mutableStateOf("") }
    draftRef.value = draft
    LaunchedEffect(conversation?.id) {
        if (restored) return@LaunchedEffect
        conversation?.let {
            if (!draftLoaded) {
                val text = composerInitialText(it.draft, field.text, initialStarter)
                field = TextFieldValue(text, TextRange(text.length))
                draftLoaded = true
            }
            attachments = viewModel.draftAttachments()
            restored = true
        }
    }

    val mentionTarget = mentionBeingTyped(field.text, field.caretBytes())?.target
    LaunchedEffect(mentionTarget, conversation?.id) {
        val target = mentionTarget
        if (target == null) {
            mentionCandidates = null
            return@LaunchedEffect
        }
        mentionSelection = 0
        mentionCandidates = viewModel.mentionCandidates(target)
    }

    LaunchedEffect(draft) {
        if (!restored) return@LaunchedEffect
        delay(DRAFT_SAVE_DEBOUNCE_MILLIS)
        viewModel.saveDraft(draft)
    }

    DisposableEffect(Unit) {
        onDispose { if (restored) viewModel.saveDraft(draftRef.value) }
    }

    val density = LocalDensity.current

    var initialScrollDone by rememberSaveable(conversation?.id) { mutableStateOf(false) }
    LaunchedEffect(conversation?.id) {
        if (initialScrollDone) return@LaunchedEffect
        snapshotFlow { transcript.messages.size to listState.layoutInfo.totalItemsCount }
            .first { (messages, items) -> messages > 0 && items >= messages }
            .let { (_, items) ->
                if (FoldContinuity.scrollsToEnd(initialScrollDone, transcript.isStreaming, false)) {
                    listState.scrollToItem(items - 1)
                }
                initialScrollDone = true
            }
    }

    LaunchedEffect(
        transcript.messages.size,
        transcript.boundaries.size,
        transcript.isStreaming,
        transcript.messages.lastOrNull(),
    ) {
        val last = listState.layoutInfo.totalItemsCount - 1
        if (last < 0 || transcript.messages.isEmpty()) return@LaunchedEffect
        val distance = listState.distanceFromEnd(density.density)
        val followsOwnSend = FoldContinuity.followsOwnSend(followSendFrom, transcript.messages.size)
        if (transcriptScrollsToEnd(followsOwnSend, transcriptRestsAtEnd(distance))) {
            listState.animateScrollToItem(last)
        }
        if (followsOwnSend) followSendFrom = null
    }

    val restsAtEnd by remember(listState, density) {
        derivedStateOf { transcriptRestsAtEnd(listState.distanceFromEnd(density.density)) }
    }

    val view = LocalView.current
    val replyingLabel = stringResource(R.string.a11y_replying)
    var wasStreaming by remember { mutableStateOf(transcript.isStreaming) }
    LaunchedEffect(transcript.isStreaming) {
        if (transcript.isStreaming) {
            if (!speakingTurn) view.announceForAccessibility(replyingLabel)
        } else if (wasStreaming) {
            transcript.messages
                .lastOrNull()
                ?.takeIf { it.role == app.whelk.core.event.Role.ASSISTANT && it.text.isNotEmpty() }
                ?.let {
                    if (speakingTurn && readAloud) {
                        speaker.finish(it.text)
                        speakingTurn = false
                    } else {
                        view.announceForAccessibility(it.text)
                    }
                }
        }
        wasStreaming = transcript.isStreaming
    }

    val streamingReply =
        transcript.messages
            .lastOrNull()
            ?.takeIf { it.role == app.whelk.core.event.Role.ASSISTANT }
            ?.text
            .orEmpty()
    LaunchedEffect(streamingReply, speakingTurn, readAloud, transcript.isStreaming) {
        if (speakingTurn && readAloud && transcript.isStreaming && streamingReply.isNotEmpty()) {
            speaker.speakNewContent(streamingReply)
        }
    }

    LaunchedEffect(transcript.pendingPermission?.requestId) {
        transcript.pendingPermission?.let { view.announceForAccessibility(it.title) }
    }

    val moveOfferDismissed by MoveOffer.dismissed.collectAsStateWithLifecycle()
    val answeredByCloud =
        lastAnswer?.cloud
            ?: servers.firstOrNull { it.id == conversation?.serverId }?.let { server ->
                server.kind.isCloud ||
                    server.cachedModels
                        .firstOrNull { it.id == conversation?.modelId }
                        ?.resolvedExposure == ModelExposure.CLOUD
            } ?: false
    val showMoveOffer =
        MoveOffer.shows(
            answeredByCloud =
                answeredByCloud &&
                    !transcript.isStreaming &&
                    transcript.messages.lastOrNull()?.role == MessageRole.ASSISTANT,
            servers = servers,
            dismissed = moveOfferDismissed,
        )

    val tabletopFold = rememberTabletopFold()
    var chatBounds by remember { mutableStateOf<ChatBounds?>(null) }
    val flexComposerMin =
        FlexMode
            .composerHeight(chatBounds, tabletopFold, with(density) { FLEX_MINIMUM_HALF.roundToPx() })
            ?.let { with(density) { it.toDp() } }

    Column(
        modifier
            .fillMaxSize()
            .background(WhelkTheme.colors.background)
            .statusBarsPadding()
            .onGloballyPositioned { coordinates ->
                val bounds = coordinates.boundsInWindow()
                chatBounds = ChatBounds(bounds.top.toInt(), bounds.bottom.toInt(), bounds.width.toInt())
            },
    ) {
        ChatHeader(
            title = conversation?.title ?: "New chat",
            subtitle = answeredBy,
            armed = conversation?.isArmed == true,
            cloud = answeredByCloud,
            onConversationSettings = { showConversationSettings = true },
            onChangesTapped = {
                showDiff = true
                viewModel.changes.load()
            },
            onRewind =
                if (conversation?.mode == SessionMode.WORK &&
                    conversation?.agentHarness == ServerKind.WHELK_DAEMON.wire
                ) {
                    {
                        viewModel.clearRefusal()
                        viewModel.loadCheckpoints()
                        showRewind = true
                    }
                } else {
                    null
                },
            harness = conversation?.agentHarness,
            host = conversation?.agentHost,
            workspace = conversation?.agentWorkspace,
            onBack = onBack,
            pane = pane,
            onAddWorkspace =
                if (servers.any { it.kind == ServerKind.WHELK_DAEMON }) {
                    {
                        viewModel.clearRefusal()
                        showArmSheet = true
                    }
                } else {
                    null
                },
            onCouncil =
                if (conversation?.agentSessionId != null) {
                    {
                        viewModel.clearRefusal()
                        showCouncilSheet = true
                    }
                } else {
                    null
                },
            onConnectors =
                if ((
                        conversation?.mode == SessionMode.WORK &&
                            conversation?.agentHarness == ServerKind.WHELK_DAEMON.wire
                    ) ||
                    (
                        conversation?.mode != SessionMode.WORK &&
                            servers.any { it.kind == ServerKind.WHELK_DAEMON }
                    )
                ) {
                    {
                        viewModel.clearRefusal()
                        viewModel.loadConnectors()
                        showConnectors = true
                    }
                } else {
                    null
                },
            onPluginStore =
                if (servers.any { it.kind == ServerKind.WHELK_DAEMON }) {
                    {
                        viewModel.clearRefusal()
                        viewModel.loadPluginStore()
                        showPluginStore = true
                    }
                } else {
                    null
                },
            onShareMarkdown = {
                viewModel.clearRefusal()
                scope.launch {
                    viewModel.exportMarkdown()?.let { export ->
                        try {
                            context.startActivity(shareChooser(context, export))
                        } catch (absent: android.content.ActivityNotFoundException) {
                            viewModel.shareHadNowhereToGo()
                        }
                    }
                }
            },
            onShareJson = {
                viewModel.clearRefusal()
                scope.launch {
                    viewModel.exportJson()?.let { export ->
                        try {
                            context.startActivity(shareChooser(context, export))
                        } catch (absent: android.content.ActivityNotFoundException) {
                            viewModel.shareHadNowhereToGo()
                        }
                    }
                }
            },
        )
        HairlineDivider()

        val brainCalls = remember(transcript.messages) { transcript.messages.brainCalls() }
        val councilMembers =
            remember(transcript.councils) {
                transcript.councils
                    .flatMap { council ->
                        council.opinions.map { it.messageId } + listOfNotNull(council.synthesis)
                    }.toSet()
            }
        val councilAnchors =
            remember(transcript.councils) {
                transcript.councils
                    .mapNotNull { council ->
                        (council.opinions.firstOrNull()?.messageId ?: council.synthesis)
                            ?.let { it to council }
                    }.toMap()
            }
        val folds = remember(transcript) { workTurnFolds(transcript) }
        val approvalInTurn =
            remember(folds) { folds.any { it.turn?.phase == uniffi.whelk_core.TurnPhase.AWAITING_APPROVAL } }
        val armedAndRunning =
            conversation?.mode == SessionMode.WORK && transcript.turnRunning
        val pendingCallMessageId =
            remember(transcript.messages, transcript.pendingPermission?.toolCallId) {
                pendingPermissionMessageId(transcript.messages, transcript.pendingPermission?.toolCallId)
            }
        val permissionCard: @Composable () -> Unit = {
            transcript.pendingPermission?.let { request ->
                PermissionCard(
                    request = request,
                    onDecide = { option ->
                        viewModel.answerPermission(request.requestId, option)
                    },
                    host = conversation?.agentHost,
                    committedOption = committedOption,
                )
            }
        }
        Box(Modifier.weight(1f).fillMaxWidth(), contentAlignment = Alignment.BottomEnd) {
            LazyColumn(
                state = listState,
                verticalArrangement = Arrangement.spacedBy(WhelkSpacing.medium),
                modifier =
                    Modifier
                        .align(Alignment.TopCenter)
                        .fillMaxSize()
                        .widthIn(max = WhelkSpacing.readingMeasure + WhelkSpacing.large * 2)
                        .nestedScroll(dismissKeyboardOnScroll)
                        .pointerInput(Unit) { detectTapGestures { focusManager.clearFocus() } },
                contentPadding =
                    androidx.compose.foundation.layout.PaddingValues(
                        horizontal = WhelkSpacing.large,
                        vertical = WhelkSpacing.medium,
                    ),
            ) {
                if (opened == null) {
                    item { TranscriptOpening() }
                } else if (transcript.messages.isEmpty() && !transcript.turnRunning) {
                    item {
                        Box(
                            Modifier.fillParentMaxSize(),
                            contentAlignment = Alignment.Center,
                        ) {
                            EmptyTranscript(
                                openingRoute(conversation, servers),
                                armed = conversation?.mode == SessionMode.WORK,
                                onArm = { showArmSheet = true },
                            )
                        }
                    }
                }

                itemsIndexed(transcript.messages, key = { _, message -> message.id }) { index, message ->
                    Column(verticalArrangement = Arrangement.spacedBy(WhelkSpacing.medium)) {
                        transcript.boundaries
                            .filter { it.afterMessageCount.toInt() == index }
                            .forEach { BoundaryDivider(it.armed, it.harness, it.host, it.workspace) }
                        councilAnchors[message.id]?.let { council ->
                            CouncilColumns(council, transcript.messages)
                        }
                        if (message.id in councilMembers) {
                            return@Column
                        }
                        val fold = folds.getOrNull(index)
                        fold?.turn?.let { turn ->
                            WorkTurnSummary(turn, transcript.messages, pendingCallMessageId == null, permissionCard)
                        }
                        documentCards(message).forEach { call -> DocumentCard(call) { reading = call.documentId } }
                        val turn = turnHolding(folds, index)
                        MessageView(
                            message,
                            fold =
                                if (fold != null && turn != null) {
                                    FoldedView(
                                        message.segments.indices.map { it.toUInt() },
                                        fold.endsTurn,
                                        answerOf(turn, folds, transcript.messages),
                                    )
                                } else {
                                    null
                                },
                            brainCalls = brainCalls,
                            onOpenChild = { child ->
                                scope.launch { viewModel.openChild(child)?.let(onOpenConversation) }
                            },
                            attachments = sentAttachments[message.id].orEmpty(),
                            loadBytes = viewModel::attachmentBytes,
                            onFork =
                                if (message.role != MessageRole.USER && !message.isStreaming) {
                                    {
                                        viewModel.clearRefusal()
                                        scope.launch {
                                            viewModel.fork(message.id)?.let(onOpenConversation)
                                        }
                                    }
                                } else {
                                    null
                                },
                            onJudge =
                                if (message.role != MessageRole.USER && !message.isStreaming) {
                                    { kind ->
                                        viewModel.clearRefusal()
                                        if (kind == VerdictKind.CORRECTED) {
                                            correction = ""
                                            correcting = message.id
                                        } else {
                                            scope.launch { viewModel.judge(message.id, kind, null) }
                                        }
                                    }
                                } else {
                                    null
                                },
                            awaitingPermissionCallId = transcript.pendingPermission?.toolCallId,
                        )
                        if (message.id == pendingCallMessageId) permissionCard()
                        if (FirstAnswer.shows(firstAnswerMessageId, message)) FirstAnswerCard()
                    }
                }

                if (transcript.boundaries.any { it.afterMessageCount.toInt() == transcript.messages.size }) {
                    item {
                        transcript.boundaries
                            .filter { it.afterMessageCount.toInt() == transcript.messages.size }
                            .forEach { BoundaryDivider(it.armed, it.harness, it.host, it.workspace) }
                    }
                }

                transcript.turnError?.let { error ->
                    item {
                        val armed = conversation?.mode == SessionMode.WORK
                        val offer =
                            if (armed) {
                                viewModel.armedRetryAt(error)?.let { at ->
                                    RouteOffer(
                                        retryAt = retryAt ?: at,
                                        scheduled = retryAt != null,
                                        continueOn = null,
                                        continueIsCloud = false,
                                        onRetryLater = viewModel::retryLaterArmed,
                                        onContinue = {},
                                    )
                                }
                            } else {
                                viewModel.offersFor(error)?.let {
                                    RouteOffer(
                                        retryAt = retryAt ?: it.retryAt,
                                        scheduled = retryAt != null,
                                        continueOn = servers.firstOrNull { row -> row.id == it.continueOn }?.name,
                                        continueIsCloud = it.continueIsCloud,
                                        onRetryLater = viewModel::retryLater,
                                        onContinue = { it.continueOn?.let(viewModel::continueOn) },
                                    )
                                }
                            }
                        ErrorNotice(
                            error,
                            onRetry =
                                if (armed) ({ viewModel.retryArmedTurn() }) else ({ viewModel.retryLastTurn() }),
                            offer = offer,
                            onEnableConnector = { viewModel.enableConnectorAndRetry(it) },
                        )
                    }
                }

                if (transcript.turnError == null &&
                    transcript.pendingPermission == null &&
                    !transcript.turnRunning &&
                    transcript.messages.lastOrNull { it.role == MessageRole.ASSISTANT }?.stopReason ==
                    app.whelk.core.event.StopReason.CANCELLED
                ) {
                    item(key = "cancelled-turn") {
                        val armed = conversation?.mode == SessionMode.WORK
                        CancelledTurnNotice(
                            onRetry = if (armed) ({ viewModel.retryArmedTurn() }) else ({ viewModel.retryLastTurn() }),
                        )
                    }
                }

                if (showMoveOffer && transcript.turnError == null) {
                    item(key = "move-offer") {
                        MoveOfferCard(onAddServer = onAddServer, onDismiss = MoveOffer::dismiss)
                    }
                }

                if (transcript.pendingPermission != null && !approvalInTurn && pendingCallMessageId == null) {
                    item { permissionCard() }
                }

                items(transcript.queuedPrompts.filter { it.isFollowUp }, key = { "follow-up-${it.id}" }) { queued ->
                    FollowUpBubble(
                        prompt = queued,
                        sending = sendingFollowUp == queued.id,
                        files = sentAttachments[queued.id].orEmpty().map { it.filename ?: it.mimeType },
                        onRetry = { viewModel.retryFollowUp(queued.id) },
                        onCancel = { viewModel.cancelFollowUp(queued.id) },
                    )
                }

                if (transcript.queuedPrompts.any { !it.isFollowUp }) {
                    item {
                        Column(Modifier.padding(top = WhelkSpacing.medium)) {
                            LedgerLabel(stringResource(R.string.chat_waiting_usage_window))
                            transcript.queuedPrompts.filterNot { it.isFollowUp }.forEach { queued ->
                                Text(
                                    text = queued.text,
                                    style = WhelkTheme.type.ui(15),
                                    color = WhelkTheme.colors.secondary,
                                    modifier = Modifier.padding(top = WhelkSpacing.tight),
                                )
                            }
                        }
                    }
                }
            }
            ScrollToLatest(
                visible = !restsAtEnd && transcript.messages.isNotEmpty(),
                onClick = { scope.launch { listState.animateScrollToItem(listState.layoutInfo.totalItemsCount - 1) } },
            )
        }

        if (showAddToSession) {
            HairlineDivider()
            AddToSessionSheet(
                hasAgentServer = servers.any { it.kind.isAgentBackend },
                researchOn = researchOn,
                onResearchChange = { viewModel.setResearch(it) },
                memoryOn = memoryOn,
                onMemoryChange = { viewModel.setMemory(it) },
                canShowConnectors =
                    (
                        conversation?.mode == SessionMode.WORK &&
                            conversation?.agentHarness == ServerKind.WHELK_DAEMON.wire
                    ) ||
                        (
                            conversation?.mode != SessionMode.WORK &&
                                servers.any { it.kind == ServerKind.WHELK_DAEMON }
                        ),
                onCamera = {
                    showAddToSession = false
                    val uri = newCameraCaptureUri(context)
                    cameraUri = uri
                    takePhoto.launch(uri)
                },
                onDevices = {
                    showAddToSession = false
                    viewModel.loadDevices()
                    showDevices = true
                },
                onSkills = {
                    showAddToSession = false
                    viewModel.loadSkills()
                    showSkills = true
                },
                onPhotos = {
                    showAddToSession = false
                    pickFiles.launch(arrayOf("image/*"))
                },
                onFiles = {
                    showAddToSession = false
                    pickFiles.launch(arrayOf("image/*", "text/*", "application/*"))
                },
                onAddProject = {
                    showAddToSession = false
                    showArmSheet = true
                },
                onPermission = {
                    showAddToSession = false
                    showArmSheet = true
                },
                onConnectors = {
                    showAddToSession = false
                    viewModel.loadConnectors()
                    showConnectors = true
                },
                onCancel = { showAddToSession = false },
            )
        }

        if (showConversationSettings) {
            HairlineDivider()
            ConversationSettingsSheet(
                conversation = conversation,
                servers = servers.filter { it.kind.isChatBackend },
                onRefresh = { viewModel.refreshModels(it) },
                onSave = { serverId, modelId, reasoningEffort, prompt ->
                    viewModel.updateConversationSettings(serverId, modelId, reasoningEffort, prompt)
                    showConversationSettings = false
                },
                onCancel = { showConversationSettings = false },
            )
        }

        if (showArmSheet) {
            HairlineDivider()
            ArmSheet(
                onExposure = { server -> viewModel.armExposure(server) },
                onMcpServers = { server -> viewModel.mcpServers(server) },
                onWorkspaces = { server -> viewModel.workspaces(server) },
                startingRung = viewModel.startingRung,
                backends = servers.filter { it.kind.isAgentBackend },
                onArm = { server, workspace, model, mcpServers, policy, git ->
                    viewModel.arm(server, workspace, "", model, mcpServers, policy, git)
                    showArmSheet = false
                },
                onCancel = { showArmSheet = false },
                onAddServer = {
                    showArmSheet = false
                    onAddServer()
                },
                teamPolicy = teamPolicy,
                managedPolicy = managedPolicy,
            )
        }

        if (showCouncilSheet) {
            HairlineDivider()
            CouncilPicker(
                prompt = draft,
                loadSeats = { viewModel.councilSeats() },
                onStart = { seats, review, chairman ->
                    val started = viewModel.startCouncil(draft, seats, review, chairman)
                    if (started) {
                        field = TextFieldValue("")
                        showCouncilSheet = false
                    }
                    started
                },
                onCancel = { showCouncilSheet = false },
            )
        }

        if (showConnectors) {
            HairlineDivider()
            ConnectorsScreen(
                connectors = connectors,
                mcpServers = sessionMcpServers,
                brought = brought,
                catalogFailed = connectorsFailed,
                readOnly = connectorsReadOnly,
                presetLeftOff = presetLeftOff,
                presetNotOffered = presetNotOffered,
                toggleError = connectorError,
                onToggle = { id, enabled -> viewModel.setConnector(id, enabled) },
                onDismissError = { viewModel.clearConnectorError() },
                onSignIn = { viewModel.loadConnectorAuthUrl(it) },
                onAccess = { id, access -> viewModel.setConnectorAccess(id, access) },
                authUrl = connectorAuthUrl,
                onDismissAuthUrl = { viewModel.clearConnectorAuthUrl() },
                onBack = { showConnectors = false },
                onRetry = { viewModel.loadConnectors() },
                modifier = Modifier.weight(1f),
                managedBy = managedPolicy?.takeIf { it.connectorAllowlist != null }?.setBy,
            )
        }

        if (showDevices) {
            HairlineDivider()
            DevicesScreen(
                state = devicesState,
                onBack = { showDevices = false },
                onRetry = { viewModel.loadDevices() },
                modifier = Modifier.weight(1f),
            )
        }

        if (showSkills) {
            HairlineDivider()
            SkillsScreen(
                state = skillsState,
                enabled = enabledSkills,
                onBack = { showSkills = false },
                onRetry = { viewModel.loadSkills() },
                onToggle = { id, on -> viewModel.toggleSkill(id, on) },
                modifier = Modifier.weight(1f),
            )
        }

        if (showPluginStore) {
            HairlineDivider()
            PluginStoreScreen(
                plugins = plugins,
                catalogFailed = pluginsFailed,
                busy = pluginBusy,
                error = pluginError,
                onInstall = { viewModel.installPlugin(it) },
                onUninstall = { viewModel.uninstallPlugin(it) },
                onDismissError = { viewModel.clearPluginError() },
                onBack = { showPluginStore = false },
                onRetry = { viewModel.loadPluginStore() },
                modifier = Modifier.weight(1f),
            )
        }

        if (showDiff) {
            HairlineDivider()
            ChangesPane(
                controller = viewModel.changes,
                onDone = { showDiff = false },
                modifier = Modifier.weight(1f),
            )
        }

        HairlineDivider()
        if (refusedForCap > 0) {
            Text(
                text =
                    LocalContext.current.resources.getQuantityString(
                        R.plurals.attachment_over_limit,
                        refusedForCap,
                        refusedForCap,
                        MAX_ATTACHMENTS_PER_TURN,
                    ),
                style = WhelkTheme.type.ui(13),
                color = WhelkTheme.colors.failure,
                modifier =
                    Modifier.padding(
                        horizontal = WhelkSpacing.gutter,
                        vertical = WhelkSpacing.tight,
                    ),
            )
            HairlineDivider()
        }
        when (transport) {
            TransportStatus.QUEUED -> R.string.chat_queued_for_network
            TransportStatus.RECONNECTING -> R.string.chat_reconnecting
            else -> null
        }?.takeIf { transcript.isStreaming || transport == TransportStatus.QUEUED }?.let { id ->
            Text(
                text = stringResource(id),
                style = WhelkTheme.type.ui(13),
                color = WhelkTheme.colors.foreground,
                modifier =
                    Modifier
                        .padding(horizontal = WhelkSpacing.gutter, vertical = WhelkSpacing.tight)
                        .testTag("chat-transport-state"),
            )
            HairlineDivider()
        }
        tailWait?.let { wait ->
            Text(
                text = stringResource(R.string.chat_tail_wait, wait.seconds, wait.attempt),
                style = WhelkTheme.type.ui(13),
                color = WhelkTheme.colors.foreground,
                modifier =
                    Modifier
                        .padding(horizontal = WhelkSpacing.gutter, vertical = WhelkSpacing.tight)
                        .testTag("chat-tail-wait"),
            )
            HairlineDivider()
        }
        movedNotice?.let { sentence ->
            Text(
                text = sentence,
                style = WhelkTheme.type.ui(13),
                color = WhelkTheme.colors.foreground,
                modifier =
                    Modifier.padding(
                        horizontal = WhelkSpacing.gutter,
                        vertical = WhelkSpacing.tight,
                    ),
            )
            HairlineDivider()
        }

        val sealToShow =
            sealWarning?.takeIf {
                conversationBanner(sealBroken = true, turnFailed = transcript.turnError != null) ==
                    ConversationBanner.BROKEN_SEAL
            }
        sealToShow?.let { sentence ->
            BrokenSealBanner(
                sentence = sentence,
                onKeepReading = viewModel::keepReading,
                onExport = {
                    viewModel.clearRefusal()
                    scope.launch {
                        viewModel.exportMarkdown()?.let { export ->
                            try {
                                context.startActivity(shareChooser(context, export))
                            } catch (absent: android.content.ActivityNotFoundException) {
                                viewModel.shareHadNowhereToGo()
                            }
                        }
                    }
                },
                onStartSealedCopy = {
                    viewModel.clearRefusal()
                    scope.launch { viewModel.startSealedCopy()?.let(onOpenConversation) }
                },
            )
            HairlineDivider()
        }

        correcting?.let { messageId ->
            AlertDialog(
                onDismissRequest = { correcting = null },
                confirmButton = {
                    TextButton(
                        enabled = correction.isNotBlank(),
                        onClick = {
                            val text = correction.trim()
                            correcting = null
                            scope.launch { viewModel.judge(messageId, VerdictKind.CORRECTED, text) }
                        },
                    ) { Text(stringResource(R.string.correct_record)) }
                },
                dismissButton = {
                    TextButton(onClick = { correcting = null }) { Text(stringResource(R.string.correct_dismiss)) }
                },
                title = { Text(stringResource(R.string.correct_title)) },
                text = {
                    OutlinedTextField(
                        value = correction,
                        onValueChange = { correction = it },
                        placeholder = { Text(stringResource(R.string.correct_hint)) },
                        minLines = 3,
                        modifier = Modifier.fillMaxWidth().testTag("correction-field"),
                    )
                },
            )
        }

        if (showRewind) {
            AlertDialog(
                onDismissRequest = { showRewind = false },
                confirmButton = {
                    TextButton(onClick = { showRewind = false }) {
                        Text(stringResource(R.string.close))
                    }
                },
                title = { Text(stringResource(R.string.rewind_to_checkpoint)) },
                text = {
                    when {
                        checkpointsFailed ->
                            Text(
                                text = stringResource(R.string.rewind_load_failed),
                                style = WhelkTheme.type.ui(15),
                                color = WhelkTheme.colors.foreground,
                            )

                        checkpoints.isEmpty() ->
                            Text(
                                text = stringResource(R.string.rewind_none),
                                style = WhelkTheme.type.ui(15),
                                color = WhelkTheme.colors.foreground,
                            )

                        else ->
                            Column(Modifier.fillMaxWidth()) {
                                Text(
                                    text = stringResource(R.string.rewind_warning),
                                    style = WhelkTheme.type.ui(13),
                                    color = WhelkTheme.colors.foreground,
                                    modifier = Modifier.padding(bottom = WhelkSpacing.tight),
                                )
                                Column(
                                    Modifier
                                        .fillMaxWidth()
                                        .heightIn(max = 360.dp)
                                        .verticalScroll(rememberScrollState()),
                                ) {
                                    checkpoints.indices.reversed().forEachIndexed { position, index ->
                                        if (position > 0) HairlineDivider()
                                        CheckpointRow(
                                            checkpoint = checkpoints[index],
                                            onClick = {
                                                showRewind = false
                                                viewModel.rewind(index)
                                            },
                                        )
                                    }
                                }
                            }
                    }
                },
            )
        }

        refusal?.let { sentence ->
            Text(
                text = sentence,
                style = WhelkTheme.type.ui(13),
                color = WhelkTheme.colors.failure,
                modifier =
                    Modifier.padding(
                        horizontal = WhelkSpacing.gutter,
                        vertical = WhelkSpacing.tight,
                    ),
            )
            HairlineDivider()
        }
        if (refused > 0) {
            Text(
                text =
                    LocalContext.current.resources
                        .getQuantityString(R.plurals.attachment_refused, refused, refused),
                style = WhelkTheme.type.ui(13),
                color = WhelkTheme.colors.failure,
                modifier =
                    Modifier.padding(
                        horizontal = WhelkSpacing.gutter,
                        vertical = WhelkSpacing.tight,
                    ),
            )
            HairlineDivider()
        }
        if (attachments.isNotEmpty()) {
            AttachmentStrip(
                attachments = attachments,
                onRemove = {
                    attachments = attachments - it
                    viewModel.saveDraftAttachments(attachments)
                    refused = 0
                    refusedForCap = 0
                },
            )
            HairlineDivider()
        }
        (meeting.problem ?: meetingNotice)?.let { sentence ->
            Text(
                text = sentence,
                style = WhelkTheme.type.ui(13),
                color = WhelkTheme.colors.failure,
                modifier =
                    Modifier.padding(
                        horizontal = WhelkSpacing.gutter,
                        vertical = WhelkSpacing.tight,
                    ),
            )
            HairlineDivider()
        }
        viewModel.commandNoticeValue?.let { notice ->
            NoticeRow(
                notice,
                "command-notice",
                onAddServer,
                onOpenSettings,
                onChooseModel = { showConversationSettings = true },
            )
            HairlineDivider()
        }
        viewModel.modelGapNoticeValue?.takeIf { !armedAndRunning }?.let { notice ->
            NoticeRow(
                notice,
                "model-gap-notice",
                onAddServer,
                onOpenSettings,
                onChooseModel = { showConversationSettings = true },
            )
            HairlineDivider()
        }
        rewindNotice?.let { sentence ->
            Text(
                text = sentence,
                style = WhelkTheme.type.ui(13),
                color = WhelkTheme.colors.foreground,
                modifier =
                    Modifier
                        .testTag("rewind-notice")
                        .padding(
                            horizontal = WhelkSpacing.gutter,
                            vertical = WhelkSpacing.tight,
                        ),
            )
            HairlineDivider()
        }
        imageNotice?.let { sentence ->
            Text(
                text = sentence,
                style = WhelkTheme.type.ui(13),
                color = WhelkTheme.colors.failure,
                modifier =
                    Modifier.padding(
                        horizontal = WhelkSpacing.gutter,
                        vertical = WhelkSpacing.tight,
                    ),
            )
            HairlineDivider()
        }
        (voice.state as? VoiceTranscriber.State.Unavailable)?.let { unavailable ->
            Text(
                text = unavailable.sentence,
                style = WhelkTheme.type.ui(13),
                color = WhelkTheme.colors.failure,
                modifier =
                    Modifier.padding(
                        horizontal = WhelkSpacing.gutter,
                        vertical = WhelkSpacing.tight,
                    ),
            )
            HairlineDivider()
        }
        mentionCandidates?.let { offered ->
            MentionPicker(
                candidates = offered.candidates,
                total = offered.total,
                selected = mentionSelection,
                onChoose = { chosen ->
                    val mention = mentionBeingTyped(field.text, field.caretBytes())
                    if (mention != null) {
                        val edit = applyMention(field.text, mention, chosen)
                        field =
                            TextFieldValue(
                                edit.text,
                                TextRange(edit.text.utf16Offset(edit.caret.toInt())),
                            )
                    }
                    mentionCandidates = null
                },
            )
        }
        Box(
            modifier =
                Modifier
                    .fillMaxWidth()
                    .background(WhelkTheme.colors.surface)
                    .then(flexComposerMin?.let { Modifier.heightIn(min = it) } ?: Modifier),
            contentAlignment = Alignment.TopCenter,
        ) {
            val pillServer =
                servers.firstOrNull { it.id == conversation?.serverId } ?: servers.firstOrNull()
            val pillModel =
                conversation?.modelId
                    ?: pillServer?.defaultModel
                    ?: pillServer?.cachedModels?.firstOrNull()?.id
            val pillEffort =
                pillModel
                    ?.let { effectiveReasoningEffort(it, conversation?.reasoningEffort) }
                    ?.let {
                        stringResource(
                            when (it) {
                                ReasoningEffort.LOW -> R.string.effort_low
                                ReasoningEffort.MEDIUM -> R.string.effort_medium
                                ReasoningEffort.HIGH -> R.string.effort_high
                            },
                        )
                    }
            Composer(
                field = field,
                onFieldChange = { field = it },
                pillModel = pillModel,
                pillEffort = pillEffort,
                onModelEffort = { showConversationSettings = true },
                streaming = transcript.isStreaming,
                opened = opened != null,
                hasAttachments = attachments.isNotEmpty(),
                focusRequester = focus,
                ownsAccent = pane?.ownsAccent ?: true,
                onFocus = { pane?.focus?.invoke(it) },
                onAttach = { showAddToSession = true },
                onDropText = { dropped ->
                    field = field.withDropped(dropped)
                    runCatching { focus.requestFocus() }
                },
                onDropFiles = takeAttachments,
                onMeeting =
                    if (transcript.isStreaming || summarizingMeeting) {
                        null
                    } else {
                        {
                            if (meeting.isRecording) {
                                val captured = meeting.finish()
                                scope.launch {
                                    summarizingMeeting = true
                                    val notes = viewModel.summarizeMeeting(captured)
                                    summarizingMeeting = false
                                    if (notes.text.isNotEmpty()) {
                                        val merged =
                                            if (draft.isEmpty()) {
                                                notes.text
                                            } else {
                                                draft + "\n\n" + notes.text
                                            }
                                        field =
                                            TextFieldValue(merged, TextRange(merged.length))
                                    }
                                    meetingNotice =
                                        if (notes.summarized) null else summaryFailedLabel
                                }
                            } else {
                                meetingNotice = null
                                meetingMicrophone.launch(Manifest.permission.RECORD_AUDIO)
                            }
                        }
                    },
                recording = meeting.isRecording,
                onGenerateImage =
                    imageServer
                        .takeIf { it.isNotBlank() && attachments.size < MAX_ATTACHMENTS_PER_TURN }
                        ?.let {
                            {
                                scope.launch {
                                    generatingImage = true
                                    imageNotice = null
                                    val made = viewModel.generateImage(draft)
                                    generatingImage = false
                                    when {
                                        made != null -> {
                                            attachments = attachments + made
                                            viewModel.saveDraftAttachments(attachments)
                                        }
                                        else -> imageNotice = viewModel.lastImageProblem
                                    }
                                }
                            }
                        },
                generatingImage = generatingImage,
                onVoice =
                    if (transcript.isStreaming) {
                        null
                    } else {
                        {
                            if (voice.isListening) {
                                voice.stop()
                            } else {
                                speaker.reset()
                                microphone.launch(Manifest.permission.RECORD_AUDIO)
                            }
                        }
                    },
                listening = voice.isListening,
                onSend = {
                    if (viewModel.send(draft, attachments)) {
                        followSendFrom = transcript.messages.size
                        haptics.lightTap()
                        field = TextFieldValue("")
                        attachments = emptyList()
                        refused = 0
                        refusedForCap = 0
                        imageNotice = null
                        viewModel.clearCommandNotice()
                        speakingTurn = false
                        speaker.reset()
                        viewModel.clearDraft()
                    }
                },
                onStop = {
                    haptics.lightTap()
                    viewModel.stop()
                },
            )
        }
    }
}

private fun shareChooser(
    context: android.content.Context,
    export: Uri,
): Intent =
    Intent
        .createChooser(
            Intent(Intent.ACTION_SEND).apply {
                type = "text/plain"
                putExtra(Intent.EXTRA_STREAM, export)
                addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            },
            context.getString(R.string.export_share_title),
        ).apply { addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION) }

@Composable
internal fun ChatHeader(
    title: String,
    subtitle: String?,
    armed: Boolean,
    cloud: Boolean,
    harness: String?,
    host: String? = null,
    workspace: String? = null,
    onBack: (() -> Unit)?,
    pane: PaneChrome? = null,
    onChangesTapped: () -> Unit,
    onShareMarkdown: () -> Unit,
    onShareJson: () -> Unit,
    onConnectors: (() -> Unit)?,
    onPluginStore: (() -> Unit)?,
    onRewind: (() -> Unit)?,
    onAddWorkspace: (() -> Unit)? = null,
    onCouncil: (() -> Unit)? = null,
    onConversationSettings: () -> Unit = {},
) {
    Row(
        Modifier
            .fillMaxWidth()
            .padding(horizontal = WhelkSpacing.large, vertical = WhelkSpacing.medium),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.medium),
    ) {
        onBack?.let { TextLink(text = stringResource(R.string.back), onClick = it) }
        Column(Modifier.weight(1f)) {
            Text(
                text = title,
                style = WhelkTheme.type.ui(17),
                color = WhelkTheme.colors.foreground,
            )
            var detailExpanded by remember { mutableStateOf(false) }
            val armedCompact = harnessDisplayName(harness)
            val armedDetail =
                listOfNotNull(
                    hostComponent(host),
                    harnessDisplayName(harness),
                    workspace?.takeIf { it.isNotEmpty() },
                ).joinToString(" · ")
            val canReveal = armed && armedDetail.isNotEmpty() && armedDetail != armedCompact
            val detail =
                when {
                    armed ->
                        if (detailExpanded && armedDetail.isNotEmpty()) {
                            armedDetail
                        } else {
                            armedCompact ?: armedDetail.takeIf { it.isNotEmpty() }
                        }
                    subtitle != null -> "Answered by $subtitle"
                    else -> null
                }
            detail?.let {
                Text(
                    text = it,
                    style = WhelkTheme.type.data(11),
                    color = if (armed) WhelkTheme.colors.work else WhelkTheme.colors.secondary,
                    modifier =
                        Modifier
                            .testTag("armed-header-detail")
                            .then(
                                if (canReveal) {
                                    Modifier.clickable(role = Role.Button) {
                                        detailExpanded = !detailExpanded
                                    }
                                } else {
                                    Modifier
                                },
                            ),
                )
            }
        }
        if (cloud) {
            SealPill(text = stringResource(R.string.cloud_badge))
        }
        if (armed) {
            val changesLabel = stringResource(R.string.a11y_changes)
            Text(
                text = stringResource(R.string.changes),
                style = WhelkTheme.type.ui(15),
                color = WhelkTheme.colors.accent,
                modifier =
                    Modifier
                        .minimumInteractiveComponentSize()
                        .clickable(onClick = onChangesTapped, role = Role.Button)
                        .semantics { contentDescription = changesLabel },
            )
        }

        var menuOpen by remember { mutableStateOf(false) }
        val optionsLabel = stringResource(R.string.a11y_conversation_options)
        Box {
            Text(
                text = "⋯",
                style = WhelkTheme.type.ui(17),
                color = WhelkTheme.colors.accent,
                modifier =
                    Modifier
                        .minimumInteractiveComponentSize()
                        .clickable(onClick = { menuOpen = true }, role = Role.Button)
                        .semantics { contentDescription = optionsLabel },
            )
            DropdownMenu(
                expanded = menuOpen,
                onDismissRequest = { menuOpen = false },
                containerColor = WhelkTheme.colors.surface,
            ) {
                DropdownMenuItem(
                    text = {
                        Text(
                            text = stringResource(R.string.export_share_markdown),
                            style = WhelkTheme.type.ui(15),
                            color = WhelkTheme.colors.foreground,
                        )
                    },
                    onClick = {
                        menuOpen = false
                        onShareMarkdown()
                    },
                )
                DropdownMenuItem(
                    text = {
                        Text(
                            text = stringResource(R.string.export_share_json),
                            style = WhelkTheme.type.ui(15),
                            color = WhelkTheme.colors.foreground,
                        )
                    },
                    onClick = {
                        menuOpen = false
                        onShareJson()
                    },
                )
                onAddWorkspace?.let { open ->
                    DropdownMenuItem(
                        text = {
                            Text(
                                text = stringResource(R.string.arm_with_agent),
                                style = WhelkTheme.type.ui(15),
                                color = WhelkTheme.colors.foreground,
                            )
                        },
                        onClick = {
                            menuOpen = false
                            open()
                        },
                    )
                }
                onCouncil?.let { open ->
                    DropdownMenuItem(
                        text = {
                            Text(
                                text = stringResource(R.string.start_council),
                                style = WhelkTheme.type.ui(15),
                                color = WhelkTheme.colors.foreground,
                            )
                        },
                        onClick = {
                            menuOpen = false
                            open()
                        },
                    )
                }
                onConnectors?.let { open ->
                    DropdownMenuItem(
                        text = {
                            Text(
                                text = stringResource(R.string.connectors_title),
                                style = WhelkTheme.type.ui(15),
                                color = WhelkTheme.colors.foreground,
                            )
                        },
                        onClick = {
                            menuOpen = false
                            open()
                        },
                    )
                }
                onPluginStore?.let { open ->
                    DropdownMenuItem(
                        text = {
                            Text(
                                text = stringResource(R.string.plugin_store_title),
                                style = WhelkTheme.type.ui(15),
                                color = WhelkTheme.colors.foreground,
                            )
                        },
                        onClick = {
                            menuOpen = false
                            open()
                        },
                    )
                }
                onRewind?.let { open ->
                    DropdownMenuItem(
                        text = {
                            Text(
                                text = stringResource(R.string.rewind_to_checkpoint),
                                style = WhelkTheme.type.ui(15),
                                color = WhelkTheme.colors.foreground,
                            )
                        },
                        onClick = {
                            menuOpen = false
                            open()
                        },
                    )
                }
                DropdownMenuItem(
                    text = {
                        Text(
                            text = stringResource(R.string.conversation_settings),
                            style = WhelkTheme.type.ui(15),
                            color = WhelkTheme.colors.foreground,
                        )
                    },
                    onClick = {
                        menuOpen = false
                        onConversationSettings()
                    },
                )
            }
        }
        pane?.let { pane ->
            val closeLabel = stringResource(R.string.pane_close)
            Text(
                text = "✕",
                style = WhelkTheme.type.ui(17),
                color = WhelkTheme.colors.accent,
                modifier =
                    Modifier
                        .minimumInteractiveComponentSize()
                        .clickable(onClick = pane.close, role = Role.Button)
                        .semantics { contentDescription = closeLabel }
                        .testTag(paneCloseTag(pane.side)),
            )
        }
    }
}

@Composable
private fun CheckpointRow(
    checkpoint: WhelkHubAdapter.Checkpoint,
    onClick: () -> Unit,
) {
    Column(
        Modifier
            .fillMaxWidth()
            .clickable(onClick = onClick, role = Role.Button)
            .padding(vertical = WhelkSpacing.medium),
        verticalArrangement = Arrangement.spacedBy(WhelkSpacing.tight),
    ) {
        Text(
            text = stringResource(R.string.rewind_turn, checkpoint.turn),
            style = WhelkTheme.type.ui(15),
            color = WhelkTheme.colors.foreground,
        )
        Text(
            text = "${checkpointTime(checkpoint.createdAt)} · ${checkpoint.commit.take(7)}",
            style = WhelkTheme.type.data(11),
            color = WhelkTheme.colors.secondary,
        )
    }
}

private fun checkpointTime(epochMillis: Long): String =
    java.text.DateFormat
        .getDateTimeInstance(java.text.DateFormat.MEDIUM, java.text.DateFormat.SHORT)
        .format(java.util.Date(epochMillis))

private fun TextFieldValue.caretBytes(): UInt {
    val caret = selection.start.coerceIn(0, text.length)
    return text
        .substring(0, caret)
        .toByteArray(Charsets.UTF_8)
        .size
        .toUInt()
}

private fun String.utf16Offset(bytes: Int): Int {
    val encoded = toByteArray(Charsets.UTF_8)
    val safe = bytes.coerceIn(0, encoded.size)
    return String(encoded, 0, safe, Charsets.UTF_8).length
}

@Composable
private fun MentionPicker(
    candidates: List<String>,
    total: Int,
    selected: Int,
    onChoose: (String) -> Unit,
) {
    Column(
        modifier =
            Modifier
                .fillMaxWidth()
                .background(WhelkTheme.colors.surface)
                .heightIn(max = 200.dp),
    ) {
        HairlineDivider()
        if (candidates.isEmpty()) {
            Text(
                text = stringResource(R.string.mention_no_matches),
                style = WhelkTheme.type.ui(13),
                color = WhelkTheme.colors.secondary,
                modifier =
                    Modifier.padding(
                        horizontal = WhelkSpacing.gutter,
                        vertical = WhelkSpacing.tight,
                    ),
            )
        } else {
            LazyColumn {
                itemsIndexed(candidates) { index, candidate ->
                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        modifier =
                            Modifier
                                .fillMaxWidth()
                                .background(
                                    if (index == selected) {
                                        WhelkTheme.colors.background
                                    } else {
                                        Color.Transparent
                                    },
                                ).clickable(role = Role.Button) { onChoose(candidate) },
                    ) {
                        Box(
                            modifier =
                                Modifier
                                    .width(2.dp)
                                    .height(28.dp)
                                    .background(
                                        if (index == selected) {
                                            WhelkTheme.colors.accent
                                        } else {
                                            Color.Transparent
                                        },
                                    ),
                        )
                        Text(
                            text = candidate,
                            style = WhelkTheme.type.data(13),
                            color = WhelkTheme.colors.foreground,
                            maxLines = 1,
                            modifier =
                                Modifier.padding(
                                    horizontal = WhelkSpacing.tight,
                                    vertical = WhelkSpacing.tight,
                                ),
                        )
                    }
                }
            }
        }
        if (total > candidates.size) {
            Text(
                text = stringResource(R.string.mention_showing_some, candidates.size, total),
                style = WhelkTheme.type.ui(13),
                color = WhelkTheme.colors.secondary,
                modifier =
                    Modifier.padding(
                        horizontal = WhelkSpacing.gutter,
                        vertical = WhelkSpacing.tight,
                    ),
            )
        }
    }
}

@Composable
private fun Composer(
    field: TextFieldValue,
    onFieldChange: (TextFieldValue) -> Unit,
    pillModel: String?,
    pillEffort: String?,
    onModelEffort: () -> Unit,
    streaming: Boolean,
    opened: Boolean,
    hasAttachments: Boolean,
    focusRequester: FocusRequester,
    ownsAccent: Boolean,
    onFocus: (Boolean) -> Unit,
    onAttach: () -> Unit,
    onDropText: (String) -> Unit,
    onDropFiles: (List<Uri>) -> Unit,
    onGenerateImage: (() -> Unit)?,
    onMeeting: (() -> Unit)?,
    recording: Boolean,
    generatingImage: Boolean,
    onVoice: (() -> Unit)?,
    listening: Boolean,
    onSend: () -> Unit,
    onStop: () -> Unit,
) {
    Column(
        Modifier
            .fillMaxWidth()
            .composerDropTarget(onText = onDropText, onFiles = onDropFiles)
            .background(WhelkTheme.colors.surface)
            .imePadding()
            .navigationBarsPadding()
            .padding(WhelkSpacing.medium),
        verticalArrangement = Arrangement.spacedBy(WhelkSpacing.small),
    ) {
        val placeholder = stringResource(R.string.composer_placeholder)
        Box(
            Modifier
                .fillMaxWidth()
                .border(
                    WhelkSpacing.hairline,
                    WhelkTheme.colors.hairlineEmphasis,
                    RectangleShape,
                ).padding(horizontal = WhelkSpacing.small, vertical = WhelkSpacing.small)
                .semantics { contentDescription = placeholder },
        ) {
            if (field.text.isEmpty()) {
                Text(
                    text = placeholder,
                    style = WhelkTheme.type.ui(17),
                    color = WhelkTheme.colors.secondary,
                )
            }
            BasicTextField(
                value = field,
                onValueChange = onFieldChange,
                textStyle = WhelkTheme.type.ui(17).copy(color = WhelkTheme.colors.foreground),
                cursorBrush = SolidColor(WhelkTheme.colors.accent),
                maxLines = 8,
                modifier =
                    Modifier
                        .fillMaxWidth()
                        .focusRequester(focusRequester)
                        .onFocusChanged { onFocus(it.isFocused) },
            )
        }
        Row(
            Modifier.fillMaxWidth().testTag("composer-toolbar"),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.small),
        ) {
            val attachLabel = stringResource(R.string.a11y_attach)
            Text(
                text = "+",
                style = WhelkTheme.type.ui(22),
                color = WhelkTheme.colors.accent,
                modifier =
                    Modifier
                        .minimumInteractiveComponentSize()
                        .clickable(onClick = onAttach, role = Role.Button)
                        .semantics { contentDescription = attachLabel }
                        .padding(horizontal = WhelkSpacing.small, vertical = WhelkSpacing.small),
            )
            pillModel?.let { model ->
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.small),
                    modifier =
                        Modifier
                            .clip(RoundedCornerShape(percent = 50))
                            .background(WhelkTheme.colors.surface)
                            .border(
                                WhelkSpacing.hairline,
                                WhelkTheme.colors.hairlineEmphasis,
                                RoundedCornerShape(percent = 50),
                            ).clickable(onClick = onModelEffort, role = Role.Button)
                            .padding(horizontal = WhelkSpacing.medium, vertical = WhelkSpacing.small)
                            .testTag("model-effort-pill"),
                ) {
                    Text(
                        text = model,
                        style = WhelkTheme.type.data(13),
                        color = WhelkTheme.colors.foreground,
                        maxLines = 1,
                    )
                    pillEffort?.let {
                        Text(
                            text = it,
                            style = WhelkTheme.type.ui(13),
                            color = WhelkTheme.colors.secondary,
                            maxLines = 1,
                        )
                    }
                }
            }
            onMeeting?.let { record ->
                val meetingLabel =
                    stringResource(
                        if (recording) R.string.a11y_meeting_stop else R.string.a11y_meeting_start,
                    )
                Text(
                    text = if (recording) "■" else "●",
                    style = WhelkTheme.type.ui(18),
                    color = if (recording) WhelkTheme.colors.accent else WhelkTheme.colors.secondary,
                    modifier =
                        Modifier
                            .minimumInteractiveComponentSize()
                            .clickable(onClick = record, role = Role.Button)
                            .semantics { contentDescription = meetingLabel }
                            .padding(horizontal = WhelkSpacing.small, vertical = WhelkSpacing.small),
                )
            }
            onGenerateImage?.let { generate ->
                val label = stringResource(R.string.a11y_generate_image)
                val enabled = field.text.isNotBlank() && !generatingImage
                Text(
                    text = if (generatingImage) "…" else "✳",
                    style = WhelkTheme.type.ui(20),
                    color =
                        if (enabled) WhelkTheme.colors.accent else WhelkTheme.colors.secondary,
                    modifier =
                        Modifier
                            .minimumInteractiveComponentSize()
                            .clickable(enabled = enabled, onClick = generate, role = Role.Button)
                            .semantics { contentDescription = label }
                            .padding(horizontal = WhelkSpacing.small, vertical = WhelkSpacing.small),
                )
            }
            Spacer(Modifier.weight(1f))
            onVoice?.let { voice ->
                val voiceLabel =
                    stringResource(
                        if (listening) R.string.a11y_voice_stop else R.string.a11y_voice_start,
                    )
                Text(
                    text = if (listening) "◉" else "◎",
                    style = WhelkTheme.type.ui(20),
                    color = if (listening) WhelkTheme.colors.accent else WhelkTheme.colors.secondary,
                    modifier =
                        Modifier
                            .minimumInteractiveComponentSize()
                            .clickable(onClick = voice, role = Role.Button)
                            .semantics { contentDescription = voiceLabel }
                            .padding(horizontal = WhelkSpacing.small, vertical = WhelkSpacing.small),
                )
            }
            val hasContent = field.text.isNotBlank() || hasAttachments
            if (streaming && !hasContent) {
                OutlineButton(label = stringResource(R.string.composer_stop), onClick = onStop)
            } else if (ownsAccent) {
                AccentButton(
                    label = "↑",
                    contentDescription = stringResource(R.string.a11y_send),
                    onClick = onSend,
                    enabled = opened && hasContent,
                    modifier = Modifier.testTag(TAG_SEND_ACCENT),
                )
            } else {
                val sendLabel = stringResource(R.string.a11y_send)
                OutlineButton(
                    label = "↑",
                    onClick = onSend,
                    enabled = opened && hasContent,
                    modifier = Modifier.semantics { contentDescription = sendLabel }.testTag(TAG_SEND_QUIET),
                )
            }
        }
    }
}

private val NOT_OPENED = TranscriptState()

@Composable
internal fun FollowUpBubble(
    prompt: QueuedPrompt,
    sending: Boolean,
    files: List<String>,
    onRetry: () -> Unit,
    onCancel: () -> Unit,
) {
    Column(
        Modifier
            .fillMaxWidth()
            .padding(vertical = WhelkSpacing.small)
            .testTag("follow-up-${prompt.state.name.lowercase()}"),
        horizontalAlignment = Alignment.End,
    ) {
        if (prompt.text.isNotEmpty()) {
            Box(
                Modifier
                    .widthIn(max = 320.dp)
                    .background(WhelkTheme.colors.surface, RoundedCornerShape(WhelkSpacing.radius))
                    .border(WhelkSpacing.hairline, WhelkTheme.colors.hairline, RoundedCornerShape(WhelkSpacing.radius))
                    .padding(horizontal = WhelkSpacing.large, vertical = WhelkSpacing.medium),
            ) {
                Text(text = prompt.text, style = WhelkTheme.type.ui(17), color = WhelkTheme.colors.foreground)
            }
        }
        files.forEach { name ->
            Text(text = name, style = WhelkTheme.type.data(11), color = WhelkTheme.colors.secondary)
        }
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(
                text =
                    stringResource(
                        when {
                            prompt.state == QueuedPromptState.FAILED -> R.string.follow_up_failed
                            prompt.state == QueuedPromptState.DELIVERED -> R.string.follow_up_held
                            else -> R.string.follow_up_queued
                        },
                    ),
                style = WhelkTheme.type.ui(13),
                color = WhelkTheme.colors.secondary,
            )
            if (prompt.state == QueuedPromptState.FAILED) {
                TextLink(
                    text = stringResource(R.string.turn_retry),
                    onClick = onRetry,
                    modifier = Modifier.padding(start = WhelkSpacing.small),
                )
            }
            if (prompt.state != QueuedPromptState.DELIVERED && !sending) {
                TextLink(
                    text = stringResource(R.string.cancel),
                    onClick = onCancel,
                    color = WhelkTheme.colors.secondary,
                    modifier = Modifier.padding(start = WhelkSpacing.small),
                )
            }
        }
    }
}

private const val DRAFT_SAVE_DEBOUNCE_MILLIS = 400L

internal fun harnessDisplayName(raw: String?): String? =
    when {
        raw.isNullOrEmpty() -> null
        raw == "whelk_daemon" -> "Whelk Server"
        raw == "opencode" -> "OpenCode"
        else -> raw
    }

@Composable
private fun NoticeRow(
    notice: ChatNotice,
    testTag: String,
    onAddServer: () -> Unit,
    onOpenSettings: () -> Unit,
    onChooseModel: () -> Unit,
) {
    Row(
        modifier =
            Modifier
                .fillMaxWidth()
                .padding(horizontal = WhelkSpacing.gutter, vertical = WhelkSpacing.tight),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.small),
    ) {
        Text(
            text = notice.text,
            style = WhelkTheme.type.ui(13),
            color = WhelkTheme.colors.foreground,
            modifier = Modifier.weight(1f).testTag(testTag),
        )
        notice.action?.let { action ->
            val label =
                when (action) {
                    NoticeAction.ADD_SERVER -> stringResource(R.string.add_whelk_server)
                    NoticeAction.OPEN_SETTINGS -> stringResource(R.string.settings)
                    NoticeAction.CHOOSE_MODEL -> stringResource(R.string.choose_a_model)
                }
            val onClick =
                when (action) {
                    NoticeAction.ADD_SERVER -> onAddServer
                    NoticeAction.OPEN_SETTINGS -> onOpenSettings
                    NoticeAction.CHOOSE_MODEL -> onChooseModel
                }
            OutlineButton(
                label = label,
                onClick = onClick,
                modifier = Modifier.testTag("$testTag-action"),
            )
        }
    }
}

@Composable
private fun MoveOfferCard(
    onAddServer: () -> Unit,
    onDismiss: () -> Unit,
) {
    Column(
        Modifier
            .fillMaxWidth()
            .padding(vertical = WhelkSpacing.medium)
            .background(WhelkTheme.colors.surface)
            .border(1.dp, WhelkTheme.colors.hairline)
            .padding(WhelkSpacing.medium)
            .testTag(TAG_MOVE_OFFER),
        verticalArrangement = Arrangement.spacedBy(WhelkSpacing.medium),
    ) {
        Text(
            text = stringResource(R.string.move_offer_message),
            style = WhelkTheme.type.ui(15),
            color = WhelkTheme.colors.foreground,
        )
        Row(horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.medium)) {
            OutlineButton(label = stringResource(R.string.move_offer_add), onClick = onAddServer)
            TextLink(text = stringResource(R.string.move_offer_dismiss), onClick = onDismiss)
        }
    }
}

const val TAG_MOVE_OFFER = "move-offer"

@Composable
private fun FirstAnswerCard() {
    Row(
        Modifier
            .fillMaxWidth()
            .padding(vertical = WhelkSpacing.medium)
            .background(WhelkTheme.colors.surface)
            .border(1.dp, WhelkTheme.colors.hairline)
            .padding(WhelkSpacing.medium),
        horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.medium),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Tuck(width = 96.dp)
        Text(
            text = stringResource(R.string.first_answer),
            style = WhelkTheme.type.ui(15),
            color = WhelkTheme.colors.foreground,
        )
    }
}

private fun LazyListState.distanceFromEnd(density: Float): Double {
    val info = layoutInfo
    val last = info.totalItemsCount - 1
    val tail = info.visibleItemsInfo.lastOrNull()
    return if (tail != null && tail.index == last) {
        (tail.offset + tail.size - info.viewportEndOffset).coerceAtLeast(0).toDouble() / density
    } else {
        Double.MAX_VALUE
    }
}

@Composable
private fun ScrollToLatest(
    visible: Boolean,
    onClick: () -> Unit,
) {
    if (!visible) return
    Box(
        Modifier
            .padding(WhelkSpacing.large)
            .size(44.dp)
            .clip(CircleShape)
            .background(WhelkTheme.colors.surface)
            .border(WhelkSpacing.hairline, WhelkTheme.colors.hairlineEmphasis, CircleShape)
            .clickable(role = Role.Button, onClick = onClick)
            .testTag("scroll-to-latest"),
        contentAlignment = Alignment.Center,
    ) {
        Icon(
            imageVector = Icons.Default.KeyboardArrowDown,
            contentDescription = stringResource(R.string.scroll_to_latest),
            tint = WhelkTheme.colors.accent,
        )
    }
}

@Composable
private fun TranscriptOpening() {
    Text(
        text = stringResource(R.string.transcript_opening),
        style = WhelkTheme.type.ui(15),
        color = WhelkTheme.colors.foreground,
        textAlign = TextAlign.Center,
        modifier = Modifier.fillMaxWidth().padding(vertical = WhelkSpacing.gutter).testTag("transcript-opening"),
    )
}

@Composable
private fun EmptyTranscript(
    line: OpeningLine,
    armed: Boolean = false,
    onArm: (() -> Unit)? = null,
) {
    val route = stringResource(line.id, *line.arguments.toTypedArray())
    Column(
        Modifier.fillMaxWidth().padding(vertical = WhelkSpacing.gutter),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Tuck(width = 96.dp, modifier = Modifier.padding(bottom = WhelkSpacing.large))
        Text(
            text = stringResource(R.string.empty_transcript_title),
            style = WhelkTheme.type.title(22),
            color = WhelkTheme.colors.foreground,
            textAlign = TextAlign.Center,
        )
        Text(
            text = route,
            style = WhelkTheme.type.ui(15),
            color = WhelkTheme.colors.foreground,
            textAlign = TextAlign.Center,
            modifier = Modifier.padding(top = WhelkSpacing.small),
        )
        if (armed) {
            Text(
                text = stringResource(R.string.empty_transcript_work_hint),
                style = WhelkTheme.type.ui(13),
                color = WhelkTheme.colors.foreground,
                textAlign = TextAlign.Center,
                modifier = Modifier.padding(top = WhelkSpacing.small),
            )
        }
        if (onArm != null && line.id != R.string.empty_transcript_no_server) {
            TextButton(
                onClick = onArm,
                modifier = Modifier.padding(top = WhelkSpacing.small).testTag("empty-arm-button"),
            ) {
                Text(
                    stringResource(
                        if (armed) R.string.work_set_workspace else R.string.arm_with_agent,
                    ),
                )
            }
        }
    }
}

internal fun hostComponent(raw: String?): String? {
    if (raw.isNullOrEmpty()) return null
    val host = runCatching { java.net.URI(raw).host }.getOrNull()
    return if (host.isNullOrEmpty()) raw else host
}

internal data class OpeningLine(
    @StringRes val id: Int,
    val arguments: List<String> = emptyList(),
)

internal fun openingRoute(
    conversation: Conversation?,
    servers: List<ServerConfig>,
): OpeningLine {
    if (conversation?.isArmed == true) {
        val where =
            listOfNotNull(
                hostComponent(conversation.agentHost),
                harnessDisplayName(conversation.agentHarness),
                conversation.agentWorkspace?.takeIf { it.isNotEmpty() },
            ).joinToString(" \u00b7 ")
        return if (where.isEmpty()) {
            OpeningLine(R.string.empty_transcript_armed_unknown)
        } else {
            OpeningLine(R.string.empty_transcript_armed, listOf(where))
        }
    }

    val pinned = servers.firstOrNull { it.id == conversation?.serverId && it.kind.isChatBackend }
    if (pinned == null) {
        return if (servers.none { it.kind.isChatBackend }) {
            OpeningLine(R.string.empty_transcript_no_server)
        } else {
            OpeningLine(R.string.empty_transcript_router)
        }
    }
    val model =
        conversation?.modelId ?: pinned.defaultModel
            ?: pinned.cachedModels.firstOrNull()?.id
            ?: return OpeningLine(R.string.empty_transcript_no_model, listOf(pinned.name))
    return OpeningLine(R.string.empty_transcript_route, listOf(model, pinned.name))
}

private val FLEX_MINIMUM_HALF = 120.dp

@Composable
private fun BrokenSealBanner(
    sentence: String,
    onKeepReading: () -> Unit,
    onExport: () -> Unit,
    onStartSealedCopy: () -> Unit,
) {
    Column(
        modifier =
            Modifier
                .fillMaxWidth()
                .padding(horizontal = WhelkSpacing.gutter, vertical = WhelkSpacing.tight),
        verticalArrangement = Arrangement.spacedBy(WhelkSpacing.tight),
    ) {
        Text(
            text = sentence,
            style = WhelkTheme.type.ui(13),
            color = WhelkTheme.colors.failure,
        )
        Text(
            text = stringResource(R.string.seal_meaning),
            style = WhelkTheme.type.ui(13),
            color = WhelkTheme.colors.foreground,
        )
        FlowRow(horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.tight)) {
            listOf(
                R.string.seal_keep_reading to onKeepReading,
                R.string.seal_export_as_is to onExport,
                R.string.seal_start_sealed_copy to onStartSealedCopy,
            ).forEach { (label, action) ->
                TextButton(onClick = action) {
                    Text(stringResource(label), style = WhelkTheme.type.ui(13), color = WhelkTheme.colors.accent)
                }
            }
        }
    }
}
