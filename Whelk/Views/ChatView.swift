import PhotosUI
import SwiftUI
import UniformTypeIdentifiers
import WhelkCore
import WhelkKit

/// A composer notice: the sentence, and an optional action that clears the block
/// it names. A notice that names a fix carries the control, so it is never a dead
/// end.
struct ComposerNotice {
  let text: String
  var action: ComposerNoticeAction?

  init(text: String, action: ComposerNoticeAction? = nil) {
    self.text = text
    self.action = action
  }
}

enum ComposerNoticeAction {
  case addServer
  case openSettings(LinkSettingsSection)
  case chooseModel

  var label: LocalizedStringKey {
    switch self {
    case .addServer: "Add Server"
    case .openSettings: "Open Settings"
    case .chooseModel: "Choose a model"
    }
  }
}

struct ChatView: View {
  #if os(iOS)
    @Environment(\.scenePhase) private var scenePhase
  #endif
  @Environment(AppEnvironment.self) private var appEnvironment
  let conversationID: ConversationID
  var pane: PaneChrome?

  private var transcript: TranscriptState {
    _ = appEnvironment.transcriptRevision
    return appEnvironment.transcript(for: conversationID)
  }
  private var composerDraft: ComposerDraft {
    appEnvironment.composerDraft(for: conversationID)
  }
  @State private var record: ConversationRecord?
  @State private var sealWarning: String?
  @State private var generatingImage = false
  @State private var voice = VoiceTranscriber()
  @State private var meeting = MeetingRecorder()
  @AppStorage(SettingsKeys.readAloud) private var readAloud = true
  @State private var speaker = VoiceSpeaker()
  @State private var speakingTurn = false
  @State private var capturingMeeting = false
  @State private var summarizingMeeting = false
  @AppStorage(SettingsKeys.imageServerURL) private var imageServerURL = ""
  @AppStorage(SettingsKeys.imageDialect) private var imageDialect = ImageDialect.openAICompatible
    .rawValue
  @AppStorage(SettingsKeys.imageModel) private var imageModel = ""
  @State private var photoItems: [PhotosPickerItem] = []
  @State private var showPhotoPicker = false
  @State private var showCamera = false
  @State private var showDevices = false
  @State private var showSkills = false
  @State private var showFileImporter = false
  @State private var showFolderGrantPicker = false
  @State private var isDropTargeted = false
  @State private var docTextCache: [String: String?] = [:]
  @State private var attachmentsByMessage: [MessageID: [MessageAttachment]] = [:]
  @State private var servers: [ServerConfig] = []
  @State private var agentServerCount = 0
  @State private var mentionTarget: String?
  @State private var mentionCandidates: [String]?
  @State private var mentionTotal = 0
  @State private var mentionSelection = 0
  @State private var composerNotice: ComposerNotice?
  /// Text-only access to the composer notice. The ~60 sites that set a plain
  /// sentence keep working through this shim; a site that also offers a control
  /// sets `composerNotice` with an action.
  private var noticeText: String? {
    get { composerNotice?.text }
    nonmutating set { composerNotice = newValue.map { ComposerNotice(text: $0) } }
  }
  @State private var permissionSeenAt: [PermissionRequestID: Date] = [:]
  @State private var respondingPermission: PermissionRequestID?
  @State private var respondingOption: PermissionOption?
  @State private var editing: EditContext?
  @State private var correcting: TranscriptMessage?
  @State private var correctionText = ""
  @State private var showConversationSettings = false
  @State private var showModelEffort = false
  @State private var showAddToSession = false
  @State private var addToSessionAction: AddToSessionAction?
  @State private var researchOn = false
  @State private var memoryOn = false
  @State private var showAddServer = false
  #if os(iOS)
    @State private var showLocalhostPreview = false
    @AppStorage(SettingsKeys.localhostPreviewPort) private var localhostPreviewPort = 3000
  #endif
  #if os(macOS)
    @State private var showInspector = false
  #endif
  @State private var showDiff = false
  @State private var showConnectors = false
  @State private var showArmSheet = false
  @State private var showCouncilSheet = false
  @State private var showRewindSheet = false
  @State private var reading: DocumentReading?
  #if os(iOS)
    @Environment(\.horizontalSizeClass) private var horizontalSizeClass
  #endif
  @State private var rewindCheckpoints: [WhelkHubAdapter.Checkpoint] = []
  @AppStorage(SettingsKeys.lastUsedServerID) private var lastUsedServerID: String?
  @AppStorage(SettingsKeys.lastUsedModelID) private var lastUsedModelID: String?
  @AppStorage(SettingsKeys.firstAnswerMessageID) private var firstAnswerMessageID = ""
  @AppStorage(SettingsKeys.automaticRouting) private var automaticRouting = false
  @AppStorage(SettingsKeys.routingPreference) private var routingPreferenceRaw: String?
  @State private var isRoutingAutomatic = false
  @FocusState private var composerFocused: Bool
  @State private var flexComposerHeight: CGFloat?
  @State private var didAutofocus = false

  private struct EditContext {
    var userMessage: TranscriptMessage
    var followingAssistantID: MessageID?
  }

  var body: some View {
    @Bindable var composerDraft = composerDraft
    let brainCalls = transcript.messages.brainCalls
    let rows = transcriptRows
    let workFolds = WorkTurnFolds(transcript)
    let turnAnswers = workFolds.answers(in: transcript.messages)
    return ScrollViewReader { proxy in
      ScrollView {
        LazyVStack(alignment: .leading, spacing: 16) {
          if !isTranscriptLoaded {
            TranscriptOpeningNotice()
          } else if transcript.messages.isEmpty, !turnIsBusy, !transcript.turnRunning {
            Group {
              if isHubConversation {
                WorkWorkspaceNotice(
                  workspace: record?.agentWorkspace,
                  onSetUp: hasAgentServer ? { showArmSheet = true } : nil)
              } else {
                EmptyTranscriptNotice(
                  route: openingRoute, hasServer: resolvedOpeningServer != nil)
              }
            }
            .containerRelativeFrame(.vertical, alignment: .center)
          }
          ForEach(rows) { row in
            switch row {
            case .message(let message):
              let fold = workFolds.fold(of: message)
              let answer = turnAnswers[message.id]
              VStack(alignment: .leading, spacing: 16) {
                if let turn = fold?.turn {
                  WorkTurnSummaryRow(turn: turn, messages: transcript.messages) {
                    if turn.phase == .awaitingApproval && pendingPermissionMessageID == nil {
                      permissionBanner
                    }
                  }
                }
                MessageView(
                  message: message,
                  isBusy: turnIsBusy,
                  attachments: attachmentsByMessage[message.id] ?? [],
                  onCopy: { copy(answer ?? message.text) },
                  onRegenerate: canRegenerate(message) ? { regenerate(message) } : nil,
                  onEditResend: canEditResend(message) ? { beginEdit(message) } : nil,
                  onFork: canFork(message) ? { fork(message) } : nil,
                  onJudge: canFork(message) ? { kind in judge(message, kind) } : nil,
                  brainCalls: brainCalls,
                  onOpenChild: { child in openChild(child) },
                  shownSteps: nil,
                  showsFooter: fold?.folded != true || fold?.endsTurn == true,
                  answer: answer,
                  awaitingPermissionCallID: transcript.pendingPermission?.toolCallID
                )
                .equatable()
                if message.id == pendingPermissionMessageID {
                  permissionBanner
                }
                ForEach(DocumentShelf.cards(in: message), id: \.id) { card in
                  DocumentCard(call: card.call) {
                    reading = DocumentReading(
                      conversationID: conversationID, documentID: card.call.documentId)
                  }
                }
                if message.id.rawValue == firstAnswerMessageID {
                  FirstAnswerMark()
                }
              }
              .id(message.id)
            case .boundary(let boundary, _):
              BoundaryDivider(boundary: boundary)
            case .council(let council):
              CouncilColumnsView(council: council, messages: transcript.messages)
                .id(TranscriptRow.ID.council(council.councilID))
            }
          }
          if let sealWarning,
            conversationBanner(
              sealBroken: true, turnFailed: transcript.turnError != nil) == .brokenSeal
          {
            BrokenSealBanner(
              message: sealWarning,
              onKeepReading: { self.sealWarning = nil },
              onExport: shareAsMarkdown,
              onStartSealedCopy: startSealedCopy
            )
          }
          if let turnError = transcript.turnError {
            TurnErrorBanner(
              message: turnError.displayMessage,
              onRetry: retryAction,
              offer: routeOffer(for: turnError),
              enableConnector: enableConnectorOffer(for: turnError)
            )
          } else if let onRetry = cancelledTurnRetry {
            CancelledTurnBanner(onRetry: onRetry)
          }
          ForEach(transcript.queuedPrompts.filter(\.isFollowUp)) { queued in
            FollowUpBubble(
              prompt: queued,
              sending: queued.id == sendingFollowUp,
              attachments: attachmentsByMessage[MessageID(queued.id.rawValue)] ?? [],
              onRetry: {
                Task { await appEnvironment.retryFollowUp(queued.id, in: conversationID) }
              },
              onCancel: { appEnvironment.cancelQueued(queued.id, in: conversationID) }
            )
          }
          ForEach(transcript.queuedPrompts.filter { !$0.isFollowUp }) { queued in
            QueuedPromptBanner(
              prompt: queued,
              canAutoSend: appEnvironment.canAutoSend(queued.id),
              onSendNow: {
                Task { await appEnvironment.fireQueued(queued.id, in: conversationID) }
              },
              onCancel: { appEnvironment.cancelQueued(queued.id, in: conversationID) }
            )
          }
          if !workFolds.holdsApproval && pendingPermissionMessageID == nil {
            permissionBanner
          }
          if let attempt = appEnvironment.reconnectAttempt(conversationID),
            transcript.isStreaming
          {
            ThinkingIndicator(
              label: String(
                localized:
                  "The connection dropped. Reconnecting to the server to resume the answer (attempt \(attempt)).",
                comment:
                  "Shown while a dropped answer reconnects to Whelk Server to read the rest. The number counts the attempts."
              )
            )
            .accessibilityIdentifier("reconnecting-indicator")
          } else if case .accepted(let model) = transcript.phase {
            ThinkingIndicator(
              label: appEnvironment.isWaitingForConnectivity(conversationID)
                ? String(
                  localized: "Waiting for a connection…",
                  comment: "Shown while a turn waits for the device to come back online.")
                : model.map {
                  String(
                    localized: "Waiting for \($0)…",
                    comment:
                      "Shown while a turn waits for its first words. The placeholder is the model id."
                  )
                }
                  ?? String(
                    localized: "Waiting for the agent…",
                    comment:
                      "Shown when a server has accepted a turn but has not said which model runs it."
                  )
            )
            .accessibilityIdentifier("pending-turn-indicator")
          } else if let pendingModel = appEnvironment.activeTurnModel(for: conversationID),
            !transcript.isStreaming
          {
            ThinkingIndicator(
              label: appEnvironment.isWaitingForConnectivity(conversationID)
                ? String(
                  localized: "Waiting for a connection…",
                  comment: "Shown while a turn waits for the device to come back online.")
                : String(
                  localized: "Waiting for \(pendingModel)…",
                  comment:
                    "Shown while a turn waits for its first words. The placeholder is the model id."
                )
            )
            .accessibilityIdentifier("pending-turn-indicator")
          }
          Color.clear
            .frame(height: 1)
            .id(Self.transcriptEnd)
        }
        .padding()
        .frame(maxWidth: Self.readingMeasure)
        .frame(maxWidth: .infinity)
      }
      .defaultScrollAnchor(.bottom)
      .overlay(alignment: .bottomTrailing) {
        ScrollToEndButton(visible: !composerDraft.isAtEnd && isTranscriptLoaded) {
          scrollToEnd(proxy)
        }
      }
      .scrollBounceBehavior(.always, axes: .vertical)
      .scrollDismissesKeyboard(.interactively)
      .onTapGesture { composerFocused = false }
      .onChange(of: conversationID, initial: true) {
        if composerDraft.isAtEnd {
          scrollToEnd(proxy)
        }
      }
      .onChange(of: rows.count) {
        if transcriptScrollsToEnd(conversationChanged: false, restedAtEnd: composerDraft.isAtEnd) {
          scrollToEnd(proxy)
        }
      }
      .onChange(of: transcript.messages.last) {
        if transcriptScrollsToEnd(conversationChanged: false, restedAtEnd: composerDraft.isAtEnd) {
          scrollToEnd(proxy)
        }
        speakStreamingReply()
      }
      .onScrollGeometryChange(for: Double.self) { geometry in
        geometry.contentSize.height + geometry.contentInsets.bottom
          - (geometry.contentOffset.y + geometry.containerSize.height)
      } action: { _, distance in
        composerDraft.isAtEnd = transcriptRestsAtEnd(distanceFromEnd: distance)
      }
      .onChange(of: transcript.isStreaming) { _, streaming in
        announceTurn(streaming: streaming)
        if !streaming,
          let answer = FirstAnswer.recorded(
            stored: firstAnswerMessageID, finished: transcript.messages.last,
            cloud: conversationIsCloud)
        {
          firstAnswerMessageID = answer
        }
        guard speakingTurn, !streaming else { return }
        if let last = transcript.messages.last, last.role == .assistant {
          speaker.finish(last.text)
        }
        speakingTurn = false
      }
      .onChange(of: transcript.pendingPermission?.requestID, initial: true) { _, id in
        if let id, permissionSeenAt[id] == nil { permissionSeenAt[id] = Date() }
        if let title = transcript.pendingPermission?.title {
          AccessibilityNotification.Announcement(title).post()
        }
      }
    }
    .background(WhelkColor.background.ignoresSafeArea())
    .safeAreaInset(edge: .bottom) {
      composer
        .frame(minHeight: flexComposerHeight, alignment: .top)
        .background {
          if flexComposerHeight != nil {
            WhelkColor.surface.ignoresSafeArea(.container, edges: .bottom)
          }
        }
    }
    .safeAreaInset(edge: .top) {
      VStack(spacing: 0) {
        if let pane {
          PaneHeader(title: record?.title ?? "", chrome: pane) { conversationOptions }
        }
        if isAgentConversation {
          ArmedHeaderView(
            host: record?.agentHost,
            harness: record?.agentHarness,
            workspace: record?.agentWorkspace
          )
          if let wait = appEnvironment.tailWaits[conversationID] {
            TailWaitView(wait: wait)
          }
        }
        if conversationIsCloud {
          CloudBadge(upstream: appEnvironment.answeredUpstream[conversationID]?.upstream)
        }
        if showsMoveOffer {
          MoveOfferBanner(
            onAdd: { showAddServer = true },
            onDismiss: { appEnvironment.dismissMoveOffer() })
        }
      }
    }
    .onGeometryChange(for: CGFloat?.self) { proxy in
      FlexMode.composerHeight(in: proxy)
    } action: { height in
      flexComposerHeight = height
    }
    .navigationTitle(pane == nil ? record?.title ?? "" : "")
    .inlineNavigationTitle()
    .toolbar {
      if pane == nil {
        if isHubConversation || appEnvironment.sessionDiffs[conversationID] != nil {
          ToolbarItem(placement: .primaryAction) {
            Button {
              showDiff = true
            } label: {
              Label("Changes", systemImage: "plus.forwardslash.minus")
            }
            .accessibilityIdentifier("changes-button")
          }
        }
        #if os(iOS)
          if isAgentConversation, previewHub != nil {
            ToolbarItem(placement: .primaryAction) {
              Button {
                showLocalhostPreview = true
              } label: {
                Label("Preview", systemImage: "safari")
              }
              .accessibilityIdentifier("localhost-preview-button")
            }
          }
        #endif
        ToolbarItem(placement: .primaryAction) {
          Menu {
            conversationOptions
          } label: {
            Label("Chat options", systemImage: "ellipsis.circle")
          }
        }
      }
    }
    #if os(macOS)
      .ledgerSheet(isPresented: $showInspector) {
        NavigationStack {
          ConnectorInspectorView(transcript: transcript)
          .toolbar {
            ToolbarItem(placement: .cancellationAction) {
              Button("Done") { showInspector = false }
            }
          }
        }
        .frame(minWidth: 760, minHeight: 480)
      }
    #endif
    .ledgerSheet(item: $correcting) { _ in correctionSheet }
    .ledgerSheet(isPresented: $showAddServer) {
      AddServerView().environment(appEnvironment)
    }
    .ledgerSheet(isPresented: $showCouncilSheet) {
      if let adapter = appEnvironment.hubAdapter(for: conversationID) {
        CouncilPickerSheet(adapter: adapter, prompt: composerDraft.text) {
          composerDraft.text = ""
        }
      }
    }
    .ledgerSheet(isPresented: $showConversationSettings, onDismiss: reloadRecord) {
      ConversationSettingsView(conversationID: conversationID)
        .environment(appEnvironment)
    }
    .ledgerSheet(isPresented: $showModelEffort, onDismiss: reloadRecord) {
      ModelEffortPicker(conversationID: conversationID)
        .environment(appEnvironment)
    }
    .ledgerSheet(isPresented: $showAddToSession, onDismiss: performAddToSession) {
      AddToSessionSheet(
        action: $addToSessionAction,
        researchOn: $researchOn,
        memoryOn: $memoryOn,
        hasAgentServer: hasAgentServer,
        isAgentConversation: isAgentConversation,
        canShowConnectors: canShowConnectors,
        canGenerateImage: !imageServerURL.trimmingCharacters(in: .whitespaces).isEmpty,
        canCaptureScreen: canCaptureScreen)
    }
    .onChange(of: researchOn) { _, newValue in
      SessionCapabilities.setResearch(newValue, for: conversationID)
    }
    .onChange(of: memoryOn) { _, newValue in
      SessionCapabilities.setMemory(newValue, for: conversationID)
      Task {
        try? await appEnvironment.setAgentConnector(
          for: conversationID, id: "memory", enabled: newValue)
      }
    }
    .ledgerSheet(isPresented: $showDiff) {
      if let adapter = appEnvironment.hubAdapter(for: conversationID) {
        ChangesView(model: ChangesModel(adapter: adapter))
      } else {
        DiffView(conversationID: conversationID).environment(appEnvironment)
      }
    }
    #if os(iOS)
      .ledgerSheet(isPresented: $showLocalhostPreview) {
        if let previewHub {
          LocalhostPreview(hub: previewHub, port: $localhostPreviewPort)
        }
      }
    #endif
    .ledgerSheet(isPresented: $showConnectors) {
      ConnectorsView(conversationID: conversationID).environment(appEnvironment)
    }
    .ledgerSheet(isPresented: $showArmSheet) {
      ArmConversationSheet(mode: .existing(conversationID)) { _ in
        reloadRecord()
      }
      .environment(appEnvironment)
    }
    .ledgerSheet(item: $reading) { shown in
      DocumentReaderSheet(reading: shown, compact: isCompactWidth)
        .environment(appEnvironment)
    }
    .ledgerSheet(isPresented: $showRewindSheet) {
      RewindCheckpointSheet(checkpoints: rewindCheckpoints) { index in
        showRewindSheet = false
        rewind(to: index)
      }
    }
    .ledgerSheet(isPresented: $showCamera) {
      CameraCaptureView { data in
        composerDraft.attachments.append(
          imageAttachmentForUpload(data: data, mimeType: "image/jpeg", filename: "photo.jpg"))
        composerFocused = true
      }
    }
    .ledgerSheet(isPresented: $showDevices) {
      DevicesView(conversationID: conversationID).environment(appEnvironment)
    }
    .ledgerSheet(isPresented: $showSkills) {
      SkillsView(conversationID: conversationID).environment(appEnvironment)
    }
    .task(id: conversationID) {
      await observeRecord()
    }
    .task(id: conversationID) {
      reloadRecord()
      reloadAttachments()
      if composerDraft.text.isEmpty, let shared = appEnvironment.consumePendingShareText() {
        composerDraft.text = shared
      }
      if composerDraft.text.isEmpty,
        let starter = appEnvironment.consumePendingStarterText(for: conversationID)
      {
        composerDraft.text = starter
      }
      let sharedFiles = appEnvironment.consumePendingShareAttachments()
      if !sharedFiles.isEmpty {
        composerDraft.attachments.append(contentsOf: sharedFiles)
      }
      appEnvironment.attachToArmedSession(conversationID)
      openTranscript()
    }
    .task(id: SealCheck(conversation: conversationID, opened: isTranscriptLoaded)) {
      guard isTranscriptLoaded else { return }
      await refreshSealWarning()
    }
    .onChange(of: appEnvironment.transcriptRevision) {
      appEnvironment.transcriptDrawn(conversationID)
      focusAnEmptyConversation()
    }
    #if os(iOS) || os(macOS)
      .onAppear { SessionAlerts.visibleConversations.insert(conversationID) }
      .onDisappear { SessionAlerts.resignVisible(conversationID) }
    #endif
    #if os(iOS)
      .onChange(of: scenePhase) { _, phase in
        switch phase {
        case .active:
          SessionAlerts.visibleConversations.insert(conversationID)
          appEnvironment.attachToArmedSession(conversationID)
        case .background:
          SessionAlerts.resignVisible(conversationID)
        default: break
        }
      }
    #endif
    .task { await observeServers() }
    .task { await observeAgentServers() }
    .task(id: resolvedOpeningServer?.id) { await checkModelGap() }
  }

  private let composerCornerRadius: CGFloat = 4
  #if os(macOS)
    private var composerButtonFont: Font { WhelkFont.system(.title2) }
    private var composerControlSize: CGFloat { 26 * WhelkFont.scale }
  #else
    private var composerButtonFont: Font { WhelkFont.system(.title) }
    private let composerControlSize: CGFloat = 34
  #endif

  private func composerControl(_ view: some View) -> some View {
    view.frame(width: composerControlSize, height: composerControlSize)
  }

  private var inputRow: some View {
    VStack(alignment: .leading, spacing: 8) {
      messageField
      composerToolbar
    }
    .buttonStyle(.plain)
    .padding(.horizontal)
    .padding(.bottom, 8)
  }

  private var composerToolbar: some View {
    HStack(spacing: 8) {
      if !turnIsBusy {
        composerControl(addButton)
      }
      if let model = pillModel {
        modelEffortPill(model: model)
      }
      Spacer(minLength: 0)
      if !turnIsBusy {
        composerControl(voiceButton)
      }
      composerControl(composerTrailingButton)
        .contextMenu { composerActions }
    }
    .accessibilityElement(children: .contain)
    .accessibilityIdentifier("composer-toolbar")
  }

  private var pillServer: ServerConfig? { resolvedOpeningServer }

  private var pillModel: String? {
    let resolved =
      record?.modelId ?? pillServer?.defaultModel ?? lastUsedModelID
      ?? pillServer?.cachedModels.first?.id
    return resolved.flatMap { $0.isEmpty ? nil : $0 }
  }

  private var pillEffort: ReasoningEffort? {
    guard let model = pillModel else { return nil }
    return effectiveReasoningEffort(modelId: model, stored: record?.reasoningEffort)
  }

  private func modelEffortPill(model: String) -> some View {
    Button {
      showModelEffort = true
    } label: {
      HStack(spacing: 6) {
        SwiftUI.Text(model)
          .font(WhelkFont.mono(.footnote))
          .foregroundStyle(WhelkColor.foreground)
          .lineLimit(1)
          .truncationMode(.middle)
        if let effort = pillEffort {
          ReasoningEffortLabel.text(effort)
            .font(WhelkFont.text(.footnote))
            .foregroundStyle(WhelkColor.secondary)
        }
      }
      .padding(.horizontal, 10)
      .padding(.vertical, 5)
      .background(WhelkColor.surface, in: Capsule())
      .overlay(Capsule().strokeBorder(WhelkColor.hairlineEmphasis, lineWidth: 1))
    }
    .buttonStyle(.plain)
    .accessibilityIdentifier("model-effort-pill")
    .accessibilityElement(children: .ignore)
    .accessibilityLabel(Text(verbatim: model))
    .accessibilityValue(pillEffort.map { ReasoningEffortLabel.text($0) } ?? Text(verbatim: ""))
  }

  private var voiceButton: some View {
    Button {
      toggleVoice()
    } label: {
      Image(systemName: voice.isListening ? "waveform.circle.fill" : "mic.circle")
        .font(composerButtonFont)
        .foregroundStyle(voice.isListening ? WhelkColor.accent : WhelkColor.secondary)
        .symbolEffect(.pulse, isActive: voice.isListening)
    }
    .accessibilityLabel(voice.isListening ? "Stop listening" : "Start voice mode")
    .accessibilityIdentifier("voice-button")
  }

  private var addButton: some View {
    Button {
      researchOn = SessionCapabilities.research(for: conversationID)
      memoryOn = SessionCapabilities.memory(for: conversationID)
      showAddToSession = true
    } label: {
      Image(systemName: "plus.circle")
        .font(composerButtonFont)
        .foregroundStyle(WhelkColor.secondary)
    }
    .accessibilityLabel("Add to Session")
    .accessibilityIdentifier("add-to-session-button")
  }

  private var canCaptureScreen: Bool {
    #if os(macOS)
      return true
    #else
      return false
    #endif
  }

  private func performAddToSession() {
    guard let chosen = addToSessionAction else { return }
    addToSessionAction = nil
    switch chosen {
    case .camera: showCamera = true
    case .devices: showDevices = true
    case .skills: showSkills = true
    case .photos: showPhotoPicker = true
    case .files: showFileImporter = true
    case .captureWindow:
      #if os(macOS)
        captureScreen(.activeWindow)
      #endif
    case .captureRegion:
      #if os(macOS)
        captureScreen(.region)
      #endif
    case .generateImage: generateImage()
    case .meeting: toggleMeetingCapture()
    case .addProject: showArmSheet = true
    case .permission: showArmSheet = true
    case .connectors: showConnectors = true
    }
  }

  private var messageField: some View {
    @Bindable var composerDraft = composerDraft
    return TextField(
      "Message", text: $composerDraft.text, selection: $composerDraft.selection, axis: .vertical
    )
    .accessibilityIdentifier("chat-composer")
    .lineLimit(1...8)
    .textFieldStyle(.plain)
    .frame(maxWidth: .infinity, alignment: .leading)
    .padding(10)
    .background(WhelkColor.surface, in: RoundedRectangle(cornerRadius: composerCornerRadius))
    .overlay(
      RoundedRectangle(cornerRadius: composerCornerRadius)
        .strokeBorder(WhelkColor.hairlineEmphasis, lineWidth: 1)
    )
    .focused($composerFocused)
    .accessibilityLabel("Message")
    .onKeyPress(keys: [.return], phases: .down) { keyPress in
      guard keyPress.modifiers.isEmpty else { return .ignored }
      return handleReturnKey()
    }
    .onKeyPress(keys: [.upArrow, .downArrow, .tab, .escape], phases: .down) { keyPress in
      guard mentionTarget != nil else { return .ignored }
      switch keyPress.key {
      case .upArrow:
        mentionSelection = max(0, mentionSelection - 1)
      case .downArrow:
        mentionSelection = min((mentionCandidates?.count ?? 1) - 1, mentionSelection + 1)
      case .tab:
        if let candidates = mentionCandidates, candidates.indices.contains(mentionSelection) {
          chooseMention(candidates[mentionSelection])
        }
      case .escape:
        mentionTarget = nil
        mentionCandidates = nil
      default:
        return .ignored
      }
      return .handled
    }
    .onChange(of: composerFocused) { _, focused in pane?.focus(focused) }
    .onChange(of: composerDraft.text) { Task { await offerMentions() } }
    .onChange(of: composerDraft.selection) { Task { await offerMentions() } }
  }

  @ViewBuilder private var mentionPicker: some View {
    VStack(alignment: .leading, spacing: 0) {
      if mentionCandidates == nil {
        SwiftUI.Text("Asking the server")
          .font(WhelkFont.text(.footnote))
          .foregroundStyle(WhelkColor.secondary)
          .padding(.horizontal, 12)
          .padding(.vertical, 8)
      } else if let candidates = mentionCandidates, candidates.isEmpty {
        SwiftUI.Text("Nothing in the workspace matches")
          .font(WhelkFont.text(.footnote))
          .foregroundStyle(WhelkColor.secondary)
          .padding(.horizontal, 12)
          .padding(.vertical, 8)
      } else if let candidates = mentionCandidates {
        ScrollView {
          VStack(alignment: .leading, spacing: 0) {
            ForEach(Array(candidates.enumerated()), id: \.offset) { index, candidate in
              Button {
                chooseMention(candidate)
              } label: {
                HStack(spacing: 8) {
                  Rectangle()
                    .fill(index == mentionSelection ? WhelkColor.accent : Color.clear)
                    .frame(width: 2)
                  SwiftUI.Text(candidate)
                    .font(WhelkFont.mono(.footnote))
                    .foregroundStyle(WhelkColor.foreground)
                    .lineLimit(1)
                    .truncationMode(.head)
                  Spacer(minLength: 0)
                }
                .padding(.vertical, 6)
                .padding(.trailing, 12)
                .background(index == mentionSelection ? WhelkColor.background : Color.clear)
                .contentShape(Rectangle())
              }
              .buttonStyle(.plain)
              .accessibilityIdentifier("mention-candidate-\(index)")
            }
          }
        }
        .frame(maxHeight: 160)
      }
      if let candidates = mentionCandidates, mentionTotal > candidates.count {
        SwiftUI.Text("Showing \(candidates.count) of \(mentionTotal) matches")
          .font(WhelkFont.text(.footnote))
          .foregroundStyle(WhelkColor.secondary)
          .padding(.horizontal, 12)
          .padding(.vertical, 6)
      }
    }
    .frame(maxWidth: .infinity, alignment: .leading)
    .background(WhelkColor.surface)
    .overlay(
      Rectangle().strokeBorder(WhelkColor.hairline, lineWidth: 1)
    )
    .padding(.horizontal)
    .accessibilityIdentifier("mention-picker")
  }

  private func offerMentions() async {
    guard let mention = mentionAtCaret() else {
      mentionTarget = nil
      mentionCandidates = nil
      return
    }
    if mentionTarget == mention.target { return }
    mentionTarget = mention.target
    mentionCandidates = nil
    mentionSelection = 0
    guard
      let answer = await appEnvironment.mentionCandidates(
        for: conversationID, prefix: mention.target)
    else {
      mentionTarget = nil
      mentionCandidates = nil
      return
    }
    guard mentionTarget == mention.target else { return }
    mentionCandidates = answer.candidates
    mentionTotal = Int(answer.total)
    mentionSelection = 0
  }

  private func mentionAtCaret() -> Mention? {
    let caret: Int
    if let selection = composerDraft.selection, case .selection(let range) = selection.indices {
      caret = composerDraft.text.utf8.distance(
        from: composerDraft.text.utf8.startIndex,
        to: range.lowerBound.samePosition(in: composerDraft.text.utf8)
          ?? composerDraft.text.utf8.endIndex)
    } else {
      caret = composerDraft.text.utf8.count
    }
    return mentionBeingTyped(text: composerDraft.text, caret: UInt32(caret))
  }

  private func chooseMention(_ chosen: String) {
    guard let mention = mentionAtCaret() else {
      mentionTarget = nil
      return
    }
    let edit = applyMention(text: composerDraft.text, mention: mention, chosen: chosen)
    composerDraft.text = edit.text
    if let caret = String.Index(
      composerDraft.text.utf8.index(composerDraft.text.utf8.startIndex, offsetBy: Int(edit.caret)),
      within: composerDraft.text)
    {
      composerDraft.selection = TextSelection(insertionPoint: caret)
    }
    mentionTarget = nil
    mentionCandidates = nil
  }

  @ViewBuilder private var composerActions: some View {
    if hasAgentServer {
      Button {
        showArmSheet = true
      } label: {
        Label("Add a workspace…", systemImage: "folder.badge.plus")
      }
    }
    Button {
      showFileImporter = true
    } label: {
      Label("Attach a file", systemImage: "folder")
    }
  }

  private var sendShortcut: KeyboardShortcut? {
    pane == nil || composerFocused ? KeyboardShortcut(.return, modifiers: .command) : nil
  }

  @ViewBuilder private var composerTrailingButton: some View {
    if turnIsBusy {
      if composerHasContent, editing == nil {
        Button {
          send()
        } label: {
          Image(systemName: "arrow.up.square")
            .font(composerButtonFont)
        }
        .keyboardShortcut(sendShortcut)
        .accessibilityLabel(followUpRoute == .steer ? SwiftUI.Text("Steer") : SwiftUI.Text("Send"))
      } else {
        Button(action: stop) {
          Image(systemName: "stop.circle.fill")
            .font(composerButtonFont)
        }
        .accessibilityLabel("Stop generating")
      }
    } else {
      Button {
        send()
      } label: {
        if pane?.ownsAccent == false {
          Image(systemName: "arrow.up.square")
            .font(composerButtonFont)
            .foregroundStyle(WhelkColor.secondary)
        } else {
          Image(systemName: "arrow.up.square.fill")
            .font(composerButtonFont)
            .symbolRenderingMode(.palette)
            .foregroundStyle(WhelkColor.background, WhelkColor.accent)
        }
      }
      .keyboardShortcut(sendShortcut)
      .disabled(
        !isTranscriptLoaded
          || (composerDraft.text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
            && composerDraft.attachments.isEmpty)
      )
      .accessibilityLabel("Send")
    }
  }

  private var pendingAttachmentsStrip: some View {
    ScrollView(.horizontal, showsIndicators: false) {
      HStack(spacing: 8) {
        ForEach(composerDraft.attachments) { attachment in
          ZStack(alignment: .topTrailing) {
            AttachmentThumbnail(attachment: attachment, size: 56)
            Button {
              composerDraft.attachments.removeAll { $0.id == attachment.id }
            } label: {
              Image(systemName: "xmark.circle.fill")
                .symbolRenderingMode(.palette)
                .foregroundStyle(WhelkColor.sealText, WhelkColor.seal)
            }
            .padding(2)
            .accessibilityLabel("Remove attachment")
          }
        }
      }
      .padding(.horizontal)
      .padding(.top, 4)
    }
  }

  private var composer: some View {
    VStack(spacing: 4) {
      if editing != nil {
        HStack {
          Label("Editing your message", systemImage: "pencil")
            .font(WhelkFont.text(.footnote))
            .foregroundStyle(WhelkColor.secondary)
          Spacer()
          Button("Cancel") {
            editing = nil
            composerDraft.text = ""
          }
          .font(WhelkFont.text(.footnote))
        }
        .padding(.horizontal)
      }
      if let notice = composerNotice
        ?? (appEnvironment.unreadableConversation == conversationID
          ? ComposerNotice(
            text: String(
              localized: "This conversation couldn't be loaded.",
              comment: "Shown above the composer when the conversation's log could not be read."))
          : nil)
        ?? (armedAndRunning
          ? nil : appEnvironment.agentNotices[conversationID].map({ ComposerNotice(text: $0) }))
        ?? appEnvironment.failoverNotice(for: conversationID).map({ ComposerNotice(text: $0) })
      {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
          SwiftUI.Text(notice.text)
            .font(WhelkFont.text(.footnote))
            .foregroundStyle(WhelkColor.foreground)
            .frame(maxWidth: .infinity, alignment: .leading)
          if let action = notice.action {
            Button(action.label) { performNoticeAction(action) }
              .font(WhelkFont.text(.footnote))
              .buttonStyle(.plain)
              .foregroundStyle(WhelkColor.accent)
              .accessibilityIdentifier("composer-notice-action")
          }
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 6)
        .glassSurface(in: RoundedRectangle(cornerRadius: 4))
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.horizontal)
      }
      if mentionTarget != nil {
        mentionPicker
      }
      if !composerDraft.attachments.isEmpty {
        pendingAttachmentsStrip
      }
      inputRow
    }
    .background {
      Color.clear
        .glassSurface(in: Rectangle())
        .ignoresSafeArea(.container, edges: .bottom)
    }
    .dropDestination(for: ComposerDrop.self) { drops, _ in
      acceptDrops(drops)
    } isTargeted: {
      isDropTargeted = $0
    }
    .overlay {
      if isDropTargeted {
        RoundedRectangle(cornerRadius: 4)
          .strokeBorder(WhelkColor.accent, style: StrokeStyle(lineWidth: 2, dash: [6]))
          .padding(4)
          .allowsHitTesting(false)
          .transition(.opacity)
      }
    }
    .photosPicker(isPresented: $showPhotoPicker, selection: $photoItems, matching: .images)
    .onChange(of: photoItems) { _, items in
      Task { await loadPickedPhotos(items) }
    }
    .fileImporter(
      isPresented: $showFileImporter,
      allowedContentTypes: [.image, .pdf, .text],
      allowsMultipleSelection: true
    ) { result in
      switch result {
      case .success(let urls): importFiles(urls)
      case .failure:
        noticeText = String(
          localized: "Couldn't open that file. Try again.",
          comment: "Shown when the file picker returned an error.")
      }
    }
    .fileImporter(
      isPresented: $showFolderGrantPicker,
      allowedContentTypes: [.folder],
      allowsMultipleSelection: false
    ) { result in
      switch result {
      case .success(let urls): grantFolder(urls.first)
      case .failure:
        noticeText = String(
          localized: "Couldn't open that folder. Try again.",
          comment: "Shown when the folder picker returned an error.")
      }
    }
  }

  private func loadPickedPhotos(_ items: [PhotosPickerItem]) async {
    for item in items {
      guard let data = try? await item.loadTransferable(type: Data.self) else { continue }
      let type = item.supportedContentTypes.first
      let mime = type?.preferredMIMEType ?? "image/jpeg"
      let name = type?.preferredFilenameExtension.map { "image.\($0)" }
      composerDraft.attachments.append(
        imageAttachmentForUpload(data: data, mimeType: mime, filename: name))
    }
    photoItems = []
  }

  #if os(macOS)
    private enum ScreenCaptureKind {
      case activeWindow
      case region
    }

    private func captureScreen(_ kind: ScreenCaptureKind) {
      Task {
        do {
          let attachment: MessageAttachment
          switch kind {
          case .activeWindow:
            attachment = try await ScreenCapture.captureActiveWindow()
          case .region:
            attachment = try await ScreenCapture.captureRegion()
          }
          composerDraft.attachments.append(attachment)
          composerFocused = true
        } catch ScreenCaptureError.cancelled {
        } catch ScreenCaptureError.permissionDenied {
          noticeText = String(
            localized:
              "Whelk needs Screen Recording permission to capture the screen. Grant it in System Settings, Privacy & Security, then try the capture again.",
            comment: "Shown when the screen capture is refused because the app lacks permission."
          )
        } catch {
          noticeText = String(
            localized: "The screen capture did not finish. Try the capture again.",
            comment: "Shown when a screen capture failed to produce an image."
          )
        }
      }
    }
  #endif

  private func acceptDrops(_ drops: [ComposerDrop]) -> Bool {
    let sorted = composerDrops(drops)
    let files = sorted.attachments
    if !files.isEmpty {
      importFiles(files)
    }
    for text in sorted.text {
      composerDraft.insertDropped(text)
    }
    if !sorted.text.isEmpty {
      composerFocused = true
    }
    return !files.isEmpty || !sorted.text.isEmpty
  }

  private func importFiles(_ urls: [URL]) {
    var failed = false
    var refused: IngestRefusal?
    for url in urls {
      let scoped = url.startAccessingSecurityScopedResource()
      defer { if scoped { url.stopAccessingSecurityScopedResource() } }
      guard let data = try? Data(contentsOf: url) else {
        failed = true
        continue
      }
      let type = UTType(filenameExtension: url.pathExtension)
      if let attachment = attachmentForImport(
        data: data, type: type, filename: url.lastPathComponent)
      {
        composerDraft.attachments.append(attachment)
      } else if let why = attachmentRefusal(data: data, type: type) {
        refused = why
      }
    }
    if failed {
      noticeText = String(
        localized: "Couldn't read that file. Whelk may not have permission to open it.",
        comment: "Shown when a picked file could not be read.")
    } else if refused == .tooLarge {
      noticeText = String(
        localized: "That file is over 20 MB, so it was not attached.",
        comment: "Shown when a picked file is larger than the attachment limit.")
    } else if refused == .unsupported {
      noticeText = String(
        localized: "That file is not an image, a PDF or a text file, so it was not attached.",
        comment: "Shown when a picked file is a kind the app cannot attach.")
    }
  }

  private func reloadAttachments() {
    attachmentsByMessage =
      (try? appEnvironment.attachments.attachmentsByMessage(in: conversationID)) ?? [:]
  }

  private func observeRecord() async {
    let store = appEnvironment.conversations
    do {
      for try await latest in store.observeConversation(id: conversationID) {
        record = latest
      }
    } catch {
    }
  }

  private func reloadRecord() {
    record = try? appEnvironment.conversations.conversation(id: conversationID)
  }

  private func observeAgentServers() async {
    do {
      let store = appEnvironment.servers
      for try await list in store.observeAgentServers() {
        agentServerCount = list.count
      }
    } catch {
    }
  }

  private func observeServers() async {
    do {
      let store = appEnvironment.servers
      if let seeded = try? store.chatServers() { servers = seeded }
      for try await list in store.observeChatServers() {
        servers = list
      }
    } catch {
    }
  }

  private func checkModelGap() async {
    guard noticeText == nil, transcript.messages.isEmpty else { return }
    guard let server = resolvedOpeningServer, !server.kind.isCloud else { return }
    let token = try? appEnvironment.servers.apiKey(for: server.id)
    if let gap = await WhelkHubAdapter.modelGap(baseURL: server.baseURL, token: token) {
      composerNotice = ComposerNotice(text: gap, action: .openSettings(.server))
    }
  }

  private func performNoticeAction(_ action: ComposerNoticeAction) {
    switch action {
    case .addServer:
      showAddServer = true
    case .openSettings(let section):
      appEnvironment.open(.settings(section: section))
    case .chooseModel:
      showModelEffort = true
    }
  }

  private var isTranscriptLoaded: Bool {
    _ = appEnvironment.transcriptRevision
    return appEnvironment.hasTranscript(for: conversationID)
  }

  private func openTranscript() {
    appEnvironment.readTranscript(of: conversationID)
    focusAnEmptyConversation()
  }

  private func focusAnEmptyConversation() {
    guard !didAutofocus, appEnvironment.hasTranscript(for: conversationID) else { return }
    didAutofocus = true
    if transcript.messages.isEmpty { composerFocused = true }
  }

  @ViewBuilder private var conversationOptions: some View {
    if hasAgentServer, !isAgentConversation {
      Button {
        showArmSheet = true
      } label: {
        Label("Add a workspace…", systemImage: "folder.badge.plus")
      }
      .accessibilityIdentifier("add-workspace-button")
    }
    if appEnvironment.hubAdapter(for: conversationID) != nil {
      Button {
        showCouncilSheet = true
      } label: {
        Label("Start a council…", systemImage: "person.3")
      }
      .accessibilityIdentifier("start-council-button")
    }
    if pane != nil, isHubConversation || appEnvironment.sessionDiffs[conversationID] != nil {
      Button {
        showDiff = true
      } label: {
        Label("Changes", systemImage: "plus.forwardslash.minus")
      }
    }
    #if os(iOS)
      if pane != nil, isAgentConversation, previewHub != nil {
        Button {
          showLocalhostPreview = true
        } label: {
          Label("Preview", systemImage: "safari")
        }
      }
    #endif
    Button {
      showConversationSettings = true
    } label: {
      Label("Chat settings", systemImage: "slider.horizontal.3")
    }
    #if os(macOS)
      Button {
        showInspector = true
      } label: {
        Label("Inspect connectors", systemImage: "magnifyingglass.circle")
      }
      .accessibilityIdentifier("connector-inspector-button")
    #endif
    if isAgentConversation {
      Button {
        beginRewind()
      } label: {
        Label("Rewind to checkpoint", systemImage: "arrow.uturn.backward")
      }
      .disabled(appEnvironment.activeTurnModel(for: conversationID) != nil)
      .accessibilityIdentifier("rewind-checkpoint-button")
    }
    if canShowConnectors {
      Button {
        showConnectors = true
      } label: {
        Label("Connectors", systemImage: "puzzlepiece.extension")
      }
    }
    Button {
      shareAsMarkdown()
    } label: {
      Label("Share as Markdown", systemImage: "square.and.arrow.up")
    }
    Button {
      shareAsJSON()
    } label: {
      Label("Share as JSON", systemImage: "square.and.arrow.up")
    }
  }

  private var turnIsBusy: Bool {
    transcript.isStreaming
      || appEnvironment.activeTurnModel(for: conversationID) != nil
      || isRoutingAutomatic
  }

  private var isAgentConversation: Bool {
    record?.mode == .work
  }

  private var composerHasContent: Bool {
    !composerDraft.text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
      || !composerDraft.attachments.isEmpty
  }

  private var followUpRoute: FollowUpRoute {
    let harness = record?.agentHarness ?? .opencode
    return WhelkCore.followUpRoute(
      turnRunning: turnIsBusy,
      followUpsWaiting: transcript.queuedPrompts.contains(where: \.isFollowUp),
      steers: isAgentConversation && (harness == .pi || harness == .opencode)
    )
  }

  private var sendingFollowUp: QueueID? {
    guard isAgentConversation, appEnvironment.followUpSends.contains(conversationID) else {
      return nil
    }
    return transcript.queuedPrompts.first { $0.isFollowUp && $0.state != .delivered }?.id
  }

  private var followUpRefused: String {
    String(
      localized: "Your message could not be saved to the record. Try again.",
      comment: "Shown when a message sent during a reply cannot be written to the record.")
  }

  private func queueFollowUp(text: String, attachments: [MessageAttachment]) {
    let queued: QueueID
    do {
      queued = try appEnvironment.queueFollowUp(text, in: conversationID)
    } catch {
      noticeText = followUpRefused
      return
    }
    composerDraft.clear()
    Haptics.lightTap()
    let id = MessageID(queued.rawValue)
    if isAgentConversation {
      saveWorkAttachments(attachments, for: id)
      let environment = appEnvironment
      let conversation = conversationID
      Task { await environment.drainArmedFollowUps(in: conversation) }
    } else {
      if !attachments.isEmpty {
        try? appEnvironment.attachments.save(attachments, for: id, in: conversationID)
        reloadAttachments()
      }
      let environment = appEnvironment
      let conversation = conversationID
      Task { await environment.drainChatFollowUps(in: conversation) }
    }
  }

  #if os(iOS)
    private var previewHub: URL? {
      guard let host = record?.agentHost, let url = URL(userEntered: host) else { return nil }
      guard url.scheme == "http" || url.scheme == "https" else { return nil }
      return url
    }
  #endif

  private var isHubConversation: Bool {
    isAgentConversation && record?.agentHarness == .whelkHub
  }

  private var canShowConnectors: Bool {
    if isHubConversation { return true }
    if isAgentConversation { return false }
    return appEnvironment.whelkServer() != nil
  }

  private enum TranscriptRow: Identifiable {
    case message(TranscriptMessage)
    case boundary(TranscriptBoundary, index: Int)
    case council(CouncilView)

    enum ID: Hashable {
      case message(MessageID)
      case boundary(Int)
      case council(String)
    }

    var id: ID {
      switch self {
      case .message(let message): .message(message.id)
      case .boundary(_, let index): .boundary(index)
      case .council(let council): .council(council.councilID)
      }
    }
  }

  /// A council owns its opinion messages and its synthesis. The transcript
  /// renders them inside one council block, so they must not also appear as
  /// loose message rows (WHK-608).
  private var councilMemberIDs: Set<MessageID> {
    var owned = Set<MessageID>()
    for council in transcript.councils {
      for column in council.opinions { owned.insert(column.messageID) }
      if let synthesis = council.synthesis { owned.insert(synthesis) }
    }
    return owned
  }

  private var transcriptRows: [TranscriptRow] {
    let messages = transcript.messages
    let boundaries = transcript.boundaries
    let owned = councilMemberIDs
    let councilAnchors: [MessageID: CouncilView] = Dictionary(
      transcript.councils.compactMap { council in
        (council.opinions.first?.messageID ?? council.synthesis).map { ($0, council) }
      },
      uniquingKeysWith: { first, _ in first }
    )

    func rowsFor(_ message: TranscriptMessage, into rows: inout [TranscriptRow]) {
      if let council = councilAnchors[message.id] {
        rows.append(.council(council))
      }
      if owned.contains(message.id) { return }
      rows.append(.message(message))
    }

    guard !boundaries.isEmpty else {
      var rows: [TranscriptRow] = []
      for message in messages { rowsFor(message, into: &rows) }
      return rows
    }

    var rows: [TranscriptRow] = []
    func appendBoundaries(precededBy count: Int) {
      for (index, boundary) in boundaries.enumerated() where boundary.afterMessageCount == count {
        rows.append(.boundary(boundary, index: index))
      }
    }
    appendBoundaries(precededBy: 0)
    for (offset, message) in messages.enumerated() {
      rowsFor(message, into: &rows)
      appendBoundaries(precededBy: offset + 1)
    }
    return rows
  }

  private var hasAgentServer: Bool { agentServerCount > 0 }

  private func disarm() {
    let environment = appEnvironment
    Task {
      do {
        try await environment.disarm(conversation: conversationID)
        reloadRecord()
      } catch AppEnvironment.AgentError.turnInProgress {
        noticeText = String(
          localized: "Stop the current turn before ending the agent session.",
          comment: "Shown when somebody ends an agent session while a turn runs.")
      } catch {
        noticeText = String(
          localized: "Couldn't end the agent session. Try again.",
          comment: "Shown when ending an agent session failed.")
      }
    }
  }

  private func beginRewind() {
    let environment = appEnvironment
    let id = conversationID
    Task {
      let list = await environment.listCheckpoints(in: id)
      if list.isEmpty {
        noticeText = String(
          localized: "No checkpoints to rewind to yet.",
          comment: "Shown when a Work session has no saved checkpoints."
        )
        return
      }
      rewindCheckpoints = list
      showRewindSheet = true
    }
  }

  private func rewind(to index: Int) {
    let environment = appEnvironment
    let id = conversationID
    Task {
      if let failure = await environment.rewind(in: id, to: index) {
        noticeText = failure
      } else {
        Haptics.success()
        noticeText = String(
          localized: "Rewound the workspace to that checkpoint.",
          comment: "Shown after a Work session rewinds to a checkpoint."
        )
      }
    }
  }

  private func canRegenerate(_ message: TranscriptMessage) -> Bool {
    !isAgentConversation
      && message.role == .assistant && message.id == transcript.messages.last?.id
  }

  private func canFork(_ message: TranscriptMessage) -> Bool {
    message.role == .assistant && !message.isStreaming
  }

  private func canEditResend(_ message: TranscriptMessage) -> Bool {
    !isAgentConversation
      && message.role == .user
      && message.id == transcript.messages.last(where: { $0.role == .user })?.id
  }

  private func copy(_ text: String) {
    Clipboard.copy(text)
    Haptics.success()
  }

  private var isCompactWidth: Bool {
    #if os(iOS)
      horizontalSizeClass == .compact
    #else
      false
    #endif
  }

  private var pendingPermissionMessageID: MessageID? {
    guard let callID = transcript.pendingPermission?.toolCallID else { return nil }
    return transcript.messages.first { message in
      message.segments.contains { segment in
        if case .toolCall(let view) = segment { return view.id == callID }
        return false
      }
    }?.id
  }

  @ViewBuilder private var permissionBanner: some View {
    if let permission = transcript.pendingPermission {
      PermissionBanner(
        request: permission,
        host: permissionHost,
        since: permissionSeenAt[permission.requestID],
        isResponding: respondingPermission == permission.requestID,
        respondingOption: respondingPermission == permission.requestID ? respondingOption : nil
      ) { option in
        respond(to: permission, selecting: option)
      }
    }
  }

  private func historyMessages(_ messages: some Sequence<TranscriptMessage>) -> [ChatMessage] {
    let carried =
      (try? appEnvironment.attachments.attachmentsWithBytes(
        in: conversationID
      )) ?? [:]
    return messages.map { historyMessage(from: $0, carrying: carried) }
  }

  private func historyMessage(
    from message: TranscriptMessage,
    carrying carried: [MessageID: [MessageAttachment]]
  ) -> ChatMessage {
    let attachments = carried[message.id] ?? []
    return ChatMessage(
      role: message.role,
      content: promptText(message.text, inlining: attachments, extract: extractCached),
      attachments: attachments
    )
  }

  private func extractCached(_ attachment: MessageAttachment) -> String? {
    if let cached = docTextCache[attachment.id] { return cached }
    let text = documentText(from: attachment)
    docTextCache[attachment.id] = text
    return text
  }

  private func handleReturnKey() -> KeyPress.Result {
    let hasText = !composerDraft.text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    if turnIsBusy {
      guard composerHasContent, editing == nil else { return .ignored }
      send()
      return .handled
    }
    if hasText || !composerDraft.attachments.isEmpty {
      send()
      return .handled
    }
    return .ignored
  }

  private func send(fromVoice: Bool = false) {
    speakingTurn = fromVoice && readAloud
    let text = composerDraft.text.trimmingCharacters(in: .whitespacesAndNewlines)
    let attachments = composerDraft.attachments
    guard !(text.isEmpty && attachments.isEmpty), isTranscriptLoaded,
      !(turnIsBusy && editing != nil)
    else { return }

    switch parseCommand(text: text) {
    case .message:
      break
    case .invalid(let refusal, let args):
      noticeText = commandRefusalSentence(refusal, args)
      return
    case .loop(let command):
      runLoopCommand(command)
      return
    case .stop:
      runCommand {
        let (sentence, stopped) = await appEnvironment.stopLoop(conversationID)
        return CommandAnswer(sentence: sentence, acted: stopped)
      }
      return
    case .spend:
      runCommand(clearsDraft: false) {
        CommandAnswer(sentence: await appEnvironment.sessionSpend(conversationID), acted: false)
      }
      return
    case .model(let model):
      switchModel(to: model)
      return
    case .folder(let action):
      runFolderCommand(action)
      return
    case .net(let action):
      runNetCommand(action)
      return
    }

    switch followUpRoute {
    case .steer:
      steer()
      return
    case .queue:
      queueFollowUp(text: text, attachments: attachments)
      return
    case .send:
      break
    }

    let mentionSnapshots = appEnvironment.resolveMentions(in: text)
    let withMentions = mentionPrompt(
      prompt: text, snapshotsJson: AppEnvironment.encodedSnapshots(mentionSnapshots))

    if let agentSessionID = record?.agentSessionId,
      !(withMentions.isEmpty && attachments.isEmpty)
    {
      sendAgentTurn(
        typed: text, prompt: withMentions, attachments: attachments,
        agentSessionID: agentSessionID, mentionSnapshots: mentionSnapshots)
      return
    }
    if automaticRoutingApplies(
      settingIsAutomatic: automaticRouting, conversationPinned: routeIsPinnedToThisConversation)
    {
      sendAutomatic(
        typed: text, prompt: withMentions, attachments: attachments,
        mentionSnapshots: mentionSnapshots)
      return
    }
    guard let context = resolveSendContext() else {
      recordNoModelKnown(typed: text, attachments: attachments)
      return
    }
    if let refusal = appEnvironment.cloudRefusal(for: context.server) {
      noticeText = refusal.userMessage
      return
    }
    let wasEmpty = transcript.messages.isEmpty
    composerDraft.clear()
    noticeText = nil
    Haptics.lightTap()

    let userMessageID = MessageID.generate()
    let options: SessionRunner.TurnOptions
    let history: [ChatMessage]
    if let editing {
      history = historyMessages(
        transcript.messages.prefix(while: { $0.id != editing.userMessage.id })
      )
      options = .init(
        userText: text,
        userMessageID: userMessageID,
        userSupersedes: editing.userMessage.id,
        assistantSupersedes: editing.followingAssistantID,
        mentionSnapshots: mentionSnapshots
      )
      self.editing = nil
    } else {
      history = historyMessages(transcript.messages)
      options = .init(
        userText: text, userMessageID: userMessageID, mentionSnapshots: mentionSnapshots)
    }

    do {
      try appEnvironment.attachments.save(attachments, for: userMessageID, in: conversationID)
    } catch {
      noticeText =
        String(
          localized:
            "The attachment could not be saved to the record (\(error.localizedDescription)). The message went without it.",
          comment:
            "Shown when an attachment could not be written to the event log. The placeholder is the system's reason."
        )
    }

    let request = ChatRequest(
      model: context.model,
      messages: history + [
        ChatMessage(
          role: .user,
          content: promptText(withMentions, inlining: attachments, extract: extractCached),
          attachments: attachments)
      ],
      systemPrompt: effectiveSystemPrompt,
      reasoningEffort: effectiveReasoningEffort(
        modelId: context.model, stored: record?.reasoningEffort)
    )
    runTurn(request, options: options, server: context.server)
    reloadAttachments()

    if wasEmpty {
      try? appEnvironment.conversations.setTitle(
        newConversationTitle(text: text, attachments: attachments), id: conversationID)
    }
  }

  private func newConversationTitle(text: String, attachments: [MessageAttachment]) -> String {
    firstMessageTitle(
      text: text, attachment: attachments.first?.filename, fallback: "Attachment")
  }

  private func sendAutomatic(
    typed: String, prompt: String, attachments: [MessageAttachment],
    mentionSnapshots: [ContextSnapshot]
  ) {
    let servers = (try? appEnvironment.servers.chatServers()) ?? []
    guard !servers.isEmpty else {
      composerNotice = ComposerNotice(
        text: String(
          localized:
            "Add a server in Settings before chatting: your Whelk Server first, or a model server you run.",
          comment: "Shown when somebody sends a message and no server is configured."),
        action: .addServer)
      return
    }
    let refusals = servers.compactMap { appEnvironment.cloudRefusal(for: $0) }
    if refusals.count == servers.count, let refusal = refusals.first {
      noticeText = refusal.userMessage
      return
    }
    let wasEmpty = transcript.messages.isEmpty
    let editingContext = editing
    composerDraft.clear()
    editing = nil
    noticeText = nil
    isRoutingAutomatic = true
    Haptics.lightTap()

    let userMessageID = MessageID.generate()
    let history: [ChatMessage]
    let options: SessionRunner.TurnOptions
    if let editingContext {
      history = historyMessages(
        transcript.messages.prefix(while: { $0.id != editingContext.userMessage.id })
      )
      options = .init(
        userText: typed,
        userMessageID: userMessageID,
        userSupersedes: editingContext.userMessage.id,
        assistantSupersedes: editingContext.followingAssistantID
      )
    } else {
      history = historyMessages(transcript.messages)
      options = .init(userText: typed, userMessageID: userMessageID)
    }
    do {
      try appEnvironment.conversations.appendBatch(
        [
          .messageStart(
            MessageStart(
              messageID: userMessageID, role: .user, supersedes: options.userSupersedes
            )),
          .messageDelta(MessageDelta(messageID: userMessageID, text: typed)),
          .messageEnd(MessageEnd(messageID: userMessageID, stopReason: .natural)),
        ], to: conversationID)
    } catch {
      composerDraft.text = typed
      composerDraft.attachments = attachments
      editing = editingContext
      isRoutingAutomatic = false
      noticeText =
        String(
          localized:
            "Your message could not be saved to the record (\(error.localizedDescription)), so it was not sent. Try again.",
          comment:
            "Shown when a message could not be written to the event log. The placeholder is the system's reason."
        )
      return
    }
    do {
      try appEnvironment.attachments.save(attachments, for: userMessageID, in: conversationID)
    } catch {
      noticeText =
        String(
          localized:
            "The attachment could not be saved to the record (\(error.localizedDescription)). The message went without it.",
          comment:
            "Shown when an attachment could not be written to the event log. The placeholder is the system's reason."
        )
    }
    reloadAttachments()
    if wasEmpty {
      try? appEnvironment.conversations.setTitle(
        newConversationTitle(text: typed, attachments: attachments), id: conversationID)
    }

    let systemPrompt = effectiveSystemPrompt
    let environment = appEnvironment
    let convo = conversationID
    let noModelServerName =
      (record?.serverId.flatMap { id in servers.first { $0.id == id } }
      ?? ModelRouter.preferredServer(among: servers) ?? servers[0]).name
    let forceResearch = SessionCapabilities.research(for: convo)
    Task {
      defer { isRoutingAutomatic = false }
      let task = forceResearch ? RouterTask.research : await TaskClassifier.classify(prompt)
      let request = ChatRequest(
        model: "",
        messages: history + [
          ChatMessage(
            role: .user, content: promptText(prompt, inlining: attachments, extract: extractCached),
            attachments: attachments)
        ],
        systemPrompt: systemPrompt
      )
      do {
        var turnOptions = options
        turnOptions.userText = nil
        let placed = try environment.placeAutomatic(request, task: task)
        if case .refuse(.noServer) = placed {
          composerNotice = ComposerNotice(
            text: String(
              localized:
                "\(noModelServerName) has no model yet. Choose one to start.",
              comment:
                "Shown when automatic routing finds a server but no model for it. The placeholder is the server name."
            ),
            action: .chooseModel)
          reloadAttachments()
          return
        }
        if case .run(let server, let routed, _) = placed {
          noticeText = String(
            localized: "Automatic · \(task.displayName) → \(routed.model)",
            comment:
              "Shown when automatic routing picked a model. The placeholders are the task kind and the model id."
          )
          lastUsedServerID = server.id.rawValue
          lastUsedModelID = routed.model
        }
        try await environment.run(placed, in: convo, options: turnOptions)
      } catch let runnerError as SessionRunner.RunnerError {
        noticeText = runnerError.userMessage
      } catch let refusal as AppEnvironment.CloudModelsOff {
        noticeText = refusal.userMessage
      } catch {
        noticeText = String(
          localized: "Couldn't start the request. Try again.",
          comment: "Shown when a chat turn could not start.")
      }
      reloadAttachments()
    }
  }

  private func beginEdit(_ message: TranscriptMessage) {
    let followingAssistant = transcript.messages
      .drop(while: { $0.id != message.id })
      .dropFirst()
      .first(where: { $0.role == .assistant })?
      .id
    editing = EditContext(userMessage: message, followingAssistantID: followingAssistant)
    composerDraft.text = message.text
    composerDraft.attachments =
      (try? appEnvironment.attachments.attachmentsWithBytes(
        in: conversationID
      )[message.id]) ?? []
    composerFocused = true
  }

  private static let untitledConversation = String(
    localized: "Conversation",
    comment: "Names a conversation with no title of its own, in an exported transcript."
  )

  private func openChild(_ child: TranscriptMessage.ChildSessionView) {
    do {
      let id = try appEnvironment.attachToChildSession(child, of: conversationID)
      appEnvironment.openConversation(id)
    } catch {
      noticeText = String(
        localized:
          "The child session could not be opened. Is your Whelk Server still reachable?",
        comment: "Shown when opening a child session of a Work session fails.")
    }
  }

  private func judge(_ message: TranscriptMessage, _ kind: VerdictKind) {
    if kind == .corrected {
      correctionText = ""
      correcting = message
      return
    }
    submitVerdict(message, kind, correction: nil)
  }

  private func submitVerdict(_ message: TranscriptMessage, _ kind: VerdictKind, correction: String?)
  {
    Task {
      do {
        try await appEnvironment.judge(
          conversation: conversationID, message: message.id, kind: kind, correction: correction)
      } catch {
        noticeText =
          String(
            localized:
              "Your verdict could not be recorded (\(error.localizedDescription)). Try again.",
            comment:
              "Shown when a verdict on an answer could not be written to the event log. The placeholder is the system's reason."
          )
      }
    }
  }

  private var correctionSheet: some View {
    VStack(alignment: .leading, spacing: 12) {
      Text("What the answer should have been")
        .font(WhelkFont.ui(15))
      TextEditor(text: $correctionText)
        .font(WhelkFont.ui(14))
        .frame(minHeight: 120)
        .accessibilityIdentifier("correction-field")
      HStack {
        Spacer()
        Button("Cancel") { correcting = nil }
          .keyboardShortcut(.cancelAction)
        Button("Record Correction") {
          if let message = correcting {
            submitVerdict(message, .corrected, correction: correctionText)
          }
          correcting = nil
        }
        .keyboardShortcut(.defaultAction)
        .disabled(correctionText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
        .accessibilityIdentifier("correction-record")
      }
    }
    .padding(16)
    .frame(minWidth: 360)
  }

  private func shareAsMarkdown() {
    let store = appEnvironment.conversations
    let id = conversationID
    let title = record?.title ?? Self.untitledConversation
    Task {
      if let sentence = await ShareSheet.shareMarkdown(
        from: store, conversationID: id, title: title
      ) {
        noticeText = sentence
      }
    }
  }

  private func shareAsJSON() {
    let store = appEnvironment.conversations
    let id = conversationID
    let title = record?.title ?? Self.untitledConversation
    Task {
      if let sentence = await ShareSheet.shareJSON(
        from: store, conversationID: id, title: title
      ) {
        noticeText = sentence
      }
    }
  }

  private func startSealedCopy() {
    do {
      guard
        let copy = try appEnvironment.conversations.startSealedCopy(from: conversationID)
      else {
        noticeText = String(
          localized:
            "No message in this conversation finished, so there is nothing to copy. The record is unchanged.",
          comment: "Shown when a broken-seal conversation holds no finished message to copy."
        )
        return
      }
      Haptics.success()
      appEnvironment.openConversation(copy.id)
    } catch {
      noticeText = String(
        localized:
          "Part of this conversation could not be read, so it was not copied. The record is unchanged.",
        comment: "Shown when copying a broken-seal conversation fails."
      )
    }
  }

  private func fork(_ message: TranscriptMessage) {
    do {
      guard
        let fork = try appEnvironment.conversations.forkConversation(
          conversationID,
          afterMessage: message.id
        )
      else {
        noticeText = String(
          localized: "Couldn't fork this conversation. Try again.",
          comment: "Shown when a fork of the conversation failed.")
        return
      }
      Haptics.success()
      appEnvironment.openConversation(fork.id)
    } catch is ForkRefused {
      noticeText = String(
        localized: "That turn can't be forked yet. Wait for it to finish.",
        comment: "Shown when somebody forks at a turn that is still running.")
    } catch {
      noticeText = String(
        localized: "Couldn't fork this conversation. Try again.",
        comment: "Shown when a fork of the conversation failed.")
    }
  }

  private func generateImage() {
    let prompt = composerDraft.text.trimmingCharacters(in: .whitespacesAndNewlines)
    guard !prompt.isEmpty, !generatingImage else { return }
    guard let url = URL(string: imageServerURL.trimmingCharacters(in: .whitespaces)),
      url.scheme != nil
    else {
      noticeText = ImageGenerationError.invalidEndpoint(imageServerURL).userMessage
      return
    }

    generatingImage = true
    Task {
      defer { generatingImage = false }
      let client = ImageGenerationClient(
        baseURL: url,
        dialect: ImageDialect(rawValue: imageDialect) ?? .openAICompatible
      )
      let model = imageModel.trimmingCharacters(in: .whitespaces)
      do {
        let data = try await client.generate(
          ImageGenerationRequest(prompt: prompt, model: model.isEmpty ? nil : model)
        )
        let mimeType = ImageGenerationClient.mimeType(of: data)
        let ext = mimeType.split(separator: "/").last.map(String.init) ?? "png"
        let attachment = MessageAttachment(
          kind: .image,
          mimeType: mimeType,
          filename: "generated.\(ext)",
          data: data
        )
        composerDraft.attachments.append(attachment)
        Haptics.success()
      } catch let error as ImageGenerationError {
        noticeText = error.userMessage
      } catch {
        noticeText = ImageGenerationError.transport(error.localizedDescription).userMessage
      }
    }
  }

  private func announceTurn(streaming: Bool) {
    guard !speakingTurn else { return }
    if streaming {
      AccessibilityNotification.Announcement(
        String(
          localized: "Replying",
          comment: "Announced to a screen reader when a reply starts arriving.")
      ).post()
      return
    }
    guard let last = transcript.messages.last, last.role == .assistant, !last.text.isEmpty
    else { return }
    AccessibilityNotification.Announcement(last.text).post()
  }

  private func speakStreamingReply() {
    guard speakingTurn, transcript.isStreaming else { return }
    guard let last = transcript.messages.last, last.role == .assistant else { return }
    speaker.speakNewContent(of: last.text)
  }

  private func toggleMeetingCapture() {
    guard !summarizingMeeting else { return }
    if capturingMeeting {
      capturingMeeting = false
      let captured = meeting.finish()
      if !captured.isEmpty, !captured.isTwoSided, let why = meeting.othersProblem {
        noticeText = why
      }
      Task { await summarizeMeeting(captured.rendered) }
      return
    }
    capturingMeeting = true
    Task {
      let started = await meeting.start()
      if !started {
        capturingMeeting = false
        noticeText =
          meeting.micProblem
          ?? String(
            localized: "Couldn't start recording.",
            comment: "Shown when a meeting recording can't be started for an unknown reason."
          )
      }
    }
  }

  private func summarizeMeeting(_ captured: String) async {
    capturingMeeting = false
    guard !captured.isEmpty else { return }
    summarizingMeeting = true
    defer { summarizingMeeting = false }

    var notes: String?
    if let context = resolveSendContext(),
      appEnvironment.allowsServer(context.server),
      let adapter = try? appEnvironment.servers.adapter(for: context.server)
    {
      notes = await MeetingCapture.notes(
        from: captured,
        model: context.model,
        using: adapter
      )
    }
    let seed = MeetingCapture.seed(notes: notes, rawTranscript: captured)
    guard !seed.isEmpty else { return }
    composerDraft.text = composerDraft.text.isEmpty ? seed : composerDraft.text + "\n\n" + seed
    if notes == nil {
      noticeText = String(
        localized: "Couldn't summarize the meeting. The transcript is in the composer.",
        comment: "Shown when a meeting summary failed. The transcript stays in the composer.")
    }
  }

  private func toggleVoice() {
    if voice.isListening {
      voice.stop()
      return
    }
    speaker.reset()
    Task {
      await voice.start { spoken in
        composerDraft.text = spoken
        send(fromVoice: true)
      }
      if case .unavailable(let why) = voice.state {
        noticeText = why
      }
    }
  }

  private func regenerate(_ message: TranscriptMessage) {
    guard !turnIsBusy, let context = resolveSendContext() else { return }
    let history = historyMessages(
      transcript.messages.prefix(while: { $0.id != message.id })
    )
    guard !history.isEmpty else { return }
    Haptics.lightTap()
    let request = ChatRequest(
      model: context.model, messages: Array(history), systemPrompt: effectiveSystemPrompt)
    runTurn(request, options: .init(assistantSupersedes: message.id), server: context.server)
  }

  private var retryAction: (() -> Void)? {
    if isAgentConversation { return { retryArmedTurn() } }
    return { retryLastTurn() }
  }

  private var cancelledTurnRetry: (() -> Void)? {
    guard !turnIsBusy, transcript.turnError == nil, transcript.pendingPermission == nil
    else { return nil }
    guard let last = transcript.messages.last(where: { $0.role == .assistant }),
      last.stopReason == .cancelled
    else { return nil }
    return retryAction
  }

  /// Retry a failed armed turn by re-prompting the session with the last user
  /// message. An agent session is bound to one model, so there is no
  /// continue-on-another-route; the agent attempts the task again.
  private func retryArmedTurn() {
    guard !turnIsBusy, let agentSessionID = record?.agentSessionId,
      let last = transcript.messages.last(where: { $0.role == .user })
    else { return }
    sendAgentTurn(
      typed: last.text, prompt: last.text, attachments: [],
      agentSessionID: agentSessionID, mentionSnapshots: [])
  }

  private func retryLastTurn() {
    guard !turnIsBusy, let context = resolveSendContext() else { return }
    let messages = transcript.messages
    guard let plan = retryPlan(roles: messages.map(\.role.rawValue)) else { return }
    let history = historyMessages(messages.prefix(Int(plan.keep)))
    let replaced = plan.supersedes.map { messages[Int($0)].id }
    let request = ChatRequest(
      model: context.model, messages: history, systemPrompt: effectiveSystemPrompt)
    runTurn(request, options: .init(assistantSupersedes: replaced), server: context.server)
  }

  private func enableConnectorOffer(for error: SessionError) -> TurnErrorBanner.EnableConnector? {
    guard error.messageKey == .connectorOff,
      let id = error.messageArgs?["connector"],
      let name = error.messageArgs?["name"]
    else { return nil }
    return TurnErrorBanner.EnableConnector(name: name) {
      Task {
        try? await appEnvironment.setAgentConnector(for: conversationID, id: id, enabled: true)
        retryArmedTurn()
      }
    }
  }

  private func routeOffer(for error: SessionError) -> RouteOffer? {
    if isAgentConversation {
      // A bound agent session has no continue-on-another-route. When the route
      // named a time in the future, offer a scheduled Retry that re-prompts the
      // session; otherwise only the immediate session Retry (retryAction) shows.
      guard let retryAfter = error.retryAfter,
        Date(timeIntervalSince1970: TimeInterval(retryAfter)) > Date()
      else { return nil }
      let scheduled = transcript.queuedPrompts.contains { !$0.isFollowUp }
      return RouteOffer(
        retryAt: scheduled
          ? nil : Date(timeIntervalSince1970: TimeInterval(retryAfter)),
        continueOn: nil,
        continueIsCloud: false,
        onRetryLater: { retryLaterArmed(at: $0) },
        onContinue: {}
      )
    }
    guard
      let offers = routeOffers(
        reason: error.messageKey?.rawValue,
        retryAfter: error.retryAfter.map(Int64.init),
        nowSeconds: Int64(Date().timeIntervalSince1970),
        rows: servers.map { RosterRow(id: $0.id.rawValue, kind: $0.kind.rawValue) },
        failed: record?.serverId?.rawValue
      )
    else { return nil }
    let scheduled = transcript.queuedPrompts.contains { !$0.isFollowUp }
    let target = offers.continueOn.flatMap { id in servers.first { $0.id.rawValue == id } }
    return RouteOffer(
      retryAt: scheduled
        ? nil : offers.retryAt.map { Date(timeIntervalSince1970: TimeInterval($0)) },
      continueOn: target?.name,
      continueIsCloud: offers.continueIsCloud,
      onRetryLater: { retryLater(at: $0) },
      onContinue: { target.map(continueOnRoute) }
    )
  }

  private func retryLater(at date: Date) {
    guard let prompt = transcript.messages.last(where: { $0.role == .user }) else { return }
    appEnvironment.queue(prompt.text, in: conversationID, reason: .rateLimit, notBefore: date) {
      @MainActor in retryLastTurn()
    }
  }

  private func retryLaterArmed(at date: Date) {
    guard let prompt = transcript.messages.last(where: { $0.role == .user }) else { return }
    appEnvironment.queue(prompt.text, in: conversationID, reason: .rateLimit, notBefore: date) {
      @MainActor in retryArmedTurn()
    }
  }

  private func continueOnRoute(_ server: ServerConfig) {
    guard !turnIsBusy, var updated = record else { return }
    guard let model = server.defaultModel ?? server.cachedModels.first?.id else {
      noticeText = String(
        localized: "\(server.name) has no model yet. Choose one to start.",
        comment: "Shown when a named server has no known model. The placeholder is the server name."
      )
      return
    }
    let messages = transcript.messages
    let from =
      record?.serverId.flatMap { id in servers.first { $0.id == id } }
      ?? ModelRouter.preferredServer(among: servers)
    guard
      let next = routeContinuation(
        messages: messages.map { RecapTurn(role: $0.role.rawValue, text: $0.text) },
        fromRoute: from?.name ?? server.name,
        systemPrompt: effectiveSystemPrompt
      )
    else { return }
    updated.serverId = server.id
    updated.modelId = model
    try? appEnvironment.conversations.updateConversation(updated)
    let prompt = Int(next.promptIndex)
    let request = ChatRequest(
      model: model,
      messages: historyMessages(messages[prompt...prompt]),
      systemPrompt: next.systemPrompt.isEmpty ? nil : next.systemPrompt
    )
    let replaced = next.supersedes.map { messages[Int($0)].id }
    Haptics.lightTap()
    runTurn(request, options: .init(assistantSupersedes: replaced), server: server)
  }

  private func stop() {
    let runner = appEnvironment.runner(for: conversationID)
    Task {
      await appEnvironment.abortAgentTurn(in: conversationID)
      await runner.stop()
    }
  }

  private func steer() {
    let text = composerDraft.text.trimmingCharacters(in: .whitespacesAndNewlines)
    guard !text.isEmpty, let agentSessionID = record?.agentSessionId else { return }
    composerDraft.text = ""
    appEnvironment.clearAgentNotice(for: conversationID)
    Haptics.lightTap()
    do {
      try appEnvironment.steerAgent(text, in: conversationID, agentSessionID: agentSessionID)
    } catch AppEnvironment.AgentError.turnNotRunning {
      let snapshots = appEnvironment.resolveMentions(in: text)
      sendAgentTurn(
        typed: text,
        prompt: mentionPrompt(
          prompt: text, snapshotsJson: AppEnvironment.encodedSnapshots(snapshots)),
        agentSessionID: agentSessionID,
        mentionSnapshots: snapshots)
    } catch {
      noticeText = String(
        localized: "Couldn't reach your server. Check its address in Settings.",
        comment: "Shown when the server did not answer.")
    }
  }

  private func commandRefusalSentence(_ refusal: CommandRefusal, _ args: [String]) -> String {
    let first = args.first ?? ""
    switch refusal {
    case .unknownCommand:
      return String(
        localized:
          "There is no /\(first) command. There are /loop, /stop, /model, /spend, /folder and /net.",
        comment: "Composer refusal: a command name this build does not know."
      )
    case .unknownFlag:
      return String(
        localized: "/loop has no --\(first). It takes --iterations, --until and --spend.",
        comment: "Composer refusal: a flag the command does not take."
      )
    case .flagNeedsValue:
      return String(
        localized: "--\(first) needs a value after it.",
        comment: "Composer refusal: a flag given with nothing after it."
      )
    case .iterationsOutOfRange:
      let maximum = args.count > 1 ? args[1] : ""
      return String(
        localized: "--iterations takes a whole number from 1 to \(maximum).",
        comment: "Composer refusal: an iteration count outside what the server accepts."
      )
    case .spendNotAnAmount:
      return String(
        localized: "--spend takes an amount like 2.50, not \"\(first)\".",
        comment: "Composer refusal: a spend value that is not an amount."
      )
    case .promptRequired:
      return String(
        localized: "/loop needs something to do, after any flags.",
        comment: "Composer refusal: a command with no prompt."
      )
    case .unclosedQuote:
      return String(
        localized: "--\(first) has an opening quote and no closing one.",
        comment: "Composer refusal: a quoted value that was never closed."
      )
    case .takesNoArguments:
      return String(
        localized: "/\(first) takes nothing after it.",
        comment: "Composer refusal: a command given an argument it has no use for."
      )
    case .modelRequired:
      return String(
        localized: "/model needs the id of a model, as the picker shows it.",
        comment: "Composer refusal: /model with no id."
      )
    case .folderNameRequired:
      return String(
        localized: "/folder forget needs the name of a folder, as /folder lists it.",
        comment: "Composer refusal: /folder forget with no name."
      )
    case .unknownFolderAction:
      return String(
        localized: "/folder has no \(first). It takes add, list and forget.",
        comment: "Composer refusal: /folder given a word it has no arm for."
      )
    case .unknownNetAction:
      return String(
        localized: "/net has no \(first). It takes status, join, leave and open.",
        comment: "Composer refusal: /net given a word it has no arm for."
      )
    }
  }

  private func runFolderCommand(_ action: FolderAction) {
    switch action {
    case .add(let path) where !path.isEmpty:
      noticeText = String(
        localized: "/folder add opens Files here. A typed path cannot be read on this platform.",
        comment: "Composer notice: a path was typed after /folder add on Apple."
      )
    case .add:
      composerDraft.text = ""
      showFolderGrantPicker = true
    case .list:
      let held = (try? appEnvironment.mentionGrants.grants()) ?? []
      composerDraft.text = ""
      noticeText =
        held.isEmpty
        ? String(
          localized: "No folders yet. /folder add lets @ reach one.",
          comment: "Composer notice: no folder has been granted."
        )
        : String(
          localized: "@ can reach: \(held.map(\.name).joined(separator: ", "))",
          comment: "Composer notice: the folders @ may reach."
        )
    case .forget(let name):
      let held = (try? appEnvironment.mentionGrants.grants()) ?? []
      composerDraft.text = ""
      guard let grant = held.first(where: { $0.name == name }) else {
        noticeText = String(
          localized: "@\(name) is not a folder this device may reach.",
          comment: "Composer notice: /folder forget named no held grant."
        )
        return
      }
      do {
        try appEnvironment.mentionGrants.remove(id: grant.id)
        noticeText = String(
          localized: "@\(name) no longer reaches anything.",
          comment: "Composer notice: a folder grant was revoked."
        )
      } catch {
        noticeText = String(
          localized: "The grant was not removed: \(error.localizedDescription)",
          comment: "Composer notice: revoking a folder grant failed."
        )
      }
    }
  }

  private func grantFolder(_ url: URL?) {
    guard let url else { return }
    let opened = url.startAccessingSecurityScopedResource()
    defer { if opened { url.stopAccessingSecurityScopedResource() } }
    do {
      let bookmark = try url.bookmarkData(
        options: bookmarkOptions, includingResourceValuesForKeys: nil, relativeTo: nil)
      let name = url.lastPathComponent
      let held = (try? appEnvironment.mentionGrants.grants()) ?? []
      if let existing = held.first(where: { appEnvironment.folderURL(for: $0) == url }) {
        try appEnvironment.mentionGrants.add(
          MentionGrantRecord(
            id: existing.id, name: name, token: bookmark.base64EncodedString(),
            grantedAt: existing.grantedAt))
        noticeText = String(
          localized: "@\(name) already reaches that folder.",
          comment: "Composer notice: the folder was already granted."
        )
        return
      }
      if held.contains(where: { $0.name == name }) {
        noticeText = String(
          localized: "@\(name) already names another folder. Forget that one first.",
          comment: "Composer notice: two granted folders share a last path segment."
        )
        return
      }
      try appEnvironment.mentionGrants.add(
        MentionGrantRecord(name: name, token: bookmark.base64EncodedString()))
      noticeText = String(
        localized: "@\(name) now reaches that folder.",
        comment: "Composer notice: a folder was granted."
      )
    } catch {
      noticeText = String(
        localized: "The grant was not saved: \(error.localizedDescription)",
        comment: "Composer notice: saving a folder grant failed."
      )
    }
  }

  private var bookmarkOptions: URL.BookmarkCreationOptions {
    #if os(macOS)
      return [.withSecurityScope]
    #else
      return []
    #endif
  }

  private struct CommandAnswer {
    var sentence: String
    var acted: Bool
  }

  private func runCommand(
    clearsDraft: Bool = true,
    _ work: @escaping () async -> CommandAnswer
  ) {
    Task {
      let answer = await work()
      if clearsDraft && answer.acted { composerDraft.text = "" }
      noticeText = answer.sentence
    }
  }

  private func switchAgentModel(to model: String) {
    runCommand {
      do {
        try await appEnvironment.setAgentModel(model, for: conversationID)
        return CommandAnswer(
          sentence: String(
            localized: "The next turn of this session uses \(model).",
            comment: "Shown when /model changed the model of an armed Work session."
          ), acted: true)
      } catch let error as AdapterError {
        return CommandAnswer(sentence: error.userMessage, acted: false)
      } catch {
        return CommandAnswer(
          sentence: String(
            localized: "The model was not changed: \(error.localizedDescription)",
            comment: "Shown when /model failed for a reason the adapter did not name."
          ), acted: false)
      }
    }
  }

  private func switchModel(to model: String) {
    if record?.mode == .work {
      switchAgentModel(to: model)
      return
    }

    runCommand {
      guard let context = resolveSendContext() else {
        return CommandAnswer(sentence: noticeText ?? "", acted: false)
      }
      do {
        let known = try await appEnvironment.catalog.models(for: context.server)
        guard known.contains(where: { $0.id == model }) else {
          return CommandAnswer(
            sentence: String(
              localized: "\(context.server.name) does not offer \(model).",
              comment: "Shown when /model names a model the server does not have."
            ), acted: false)
        }
        try appEnvironment.conversations.setModelID(model, id: conversationID)
        return CommandAnswer(
          sentence: String(
            localized: "This conversation now uses \(model).",
            comment: "Shown when /model switched the conversation's model."
          ), acted: true)
      } catch let error as AdapterError {
        return CommandAnswer(sentence: error.userMessage, acted: false)
      } catch {
        return CommandAnswer(
          sentence: String(
            localized: "The model was not changed: \(error.localizedDescription)",
            comment: "Shown when /model failed for a reason the adapter did not name."
          ), acted: false)
      }
    }
  }

  private func runNetCommand(_ action: NetAction) {
    #if DIRECT_BUILD
      noticeText = String(
        localized: "The private network is not available on this build yet.",
        comment:
          "Shown when /net is used on the direct macOS build, where the tunnel cannot start until system-extension packaging lands."
      )
    #else
      guard
        let server = (try? appEnvironment.servers.servers())?.first(where: { $0.kind == .whelkHub })
      else {
        noticeText = String(
          localized: "This device has no Whelk Server, so there is no private network to join.",
          comment: "Shown when /net is used with no Whelk Server configured.")
        return
      }
      let token = try? appEnvironment.servers.apiKey(for: server.id)
      let secrets = KeychainSecretStore(service: "app.whelk.server-api-key")
      guard let deviceID = try? OverlayKey.deviceIdentifier(in: secrets) else {
        noticeText = OverlayManager.noIdentity
        return
      }
      let manager = OverlayManager()

      composerDraft.text = ""
      Task {
        let status: OverlayStatus
        switch action {
        case .status:
          status = await manager.status()
        case .join:
          let key = (try? OverlayKey.loadOrCreate(in: secrets)) ?? ""
          status = await manager.join(
            server: server, token: token, deviceID: deviceID, privateKey: key)
        case .leave:
          status = await manager.leave(
            server: server, token: token, deviceID: deviceID, secrets: secrets)
        case .open:
          status = .reported(
            await OverlayEnrollment().openPort(baseURL: server.baseURL, token: token))
        }
        noticeText = status.sentence
      }
    #endif
  }

  private func runLoopCommand(_ command: LoopCommand) {
    let conversationID = conversationID
    Task {
      let failure = await appEnvironment.armLoop(
        conversationID,
        prompt: command.prompt,
        maxIterations: command.maxIterations,
        doneMarker: command.doneMarker,
        maxSpendMicros: command.maxSpendMicros
      )
      if let failure {
        noticeText = failure
        return
      }
      composerDraft.text = ""
      Haptics.lightTap()
      noticeText = loopArmedNotice(command)
    }
  }

  private func loopArmedNotice(_ command: LoopCommand) -> String {
    if command.maxSpendMicros == 0 {
      return String(
        localized: "Loop set for \(command.maxIterations) turns. No paid calls.",
        comment: "Shown when a loop starts with the default spend cap of zero."
      )
    }
    return String(
      localized:
        "Loop set for \(command.maxIterations) turns, up to \(spendLabel(micros: command.maxSpendMicros)) in paid calls.",
      comment: "Shown when a loop starts with a spend cap."
    )
  }

  private func sendAgentTurn(
    typed: String, prompt: String, attachments: [MessageAttachment] = [],
    agentSessionID: String, mentionSnapshots: [ContextSnapshot]
  ) {
    let needsTitle = ConversationStore.isUntitled(record?.title ?? "")
    composerDraft.text = ""
    if !attachments.isEmpty { composerDraft.clear() }
    noticeText = nil
    appEnvironment.clearAgentNotice(for: conversationID)
    Haptics.lightTap()
    let turn = workTurnPrompt(
      Board.prompt(prompt, in: conversationID, store: appEnvironment.conversations),
      attaching: attachments, extract: extractCached)
    let userMessageID = MessageID.generate()
    saveWorkAttachments(attachments, for: userMessageID)
    let host = record?.agentHost.flatMap { URL(userEntered: $0) }
    let request = ChatRequest(
      model: host.map { appEnvironment.agentModel(forHost: $0) } ?? appEnvironment.agentModel,
      messages: [ChatMessage(role: .user, content: turn.text)]
    )
    let environment = appEnvironment
    Task {
      do {
        try await environment.runAgentTurn(
          request, in: conversationID,
          agentSessionID: agentSessionID,
          options: .init(
            userText: typed, userMessageID: userMessageID, mentionSnapshots: mentionSnapshots,
            images: turn.images)
        )
      } catch let runnerError as SessionRunner.RunnerError {
        noticeText = runnerError.userMessage
      } catch {
        noticeText = String(
          localized: "Couldn't reach your server. Check its address in Settings.",
          comment: "Shown when the server did not answer.")
      }
    }
    if needsTitle {
      try? appEnvironment.conversations.setTitle(
        newConversationTitle(text: typed, attachments: attachments), id: conversationID)
    }
  }

  private var armedAndRunning: Bool {
    record?.mode == .work && (transcript.turnRunning || turnIsBusy)
  }

  private func saveWorkAttachments(_ attachments: [MessageAttachment], for userMessageID: MessageID)
  {
    guard !attachments.isEmpty else { return }
    do {
      try appEnvironment.attachments.save(attachments, for: userMessageID, in: conversationID)
    } catch {
      noticeText =
        String(
          localized:
            "The attachment could not be saved to the record (\(error.localizedDescription)). The agent still received its text.",
          comment:
            "Shown when an attachment for an agent turn could not be written to the event log. The placeholder is the system's reason."
        )
    }
    reloadAttachments()
  }

  private func respond(to request: PermissionRequest, selecting option: PermissionOption) {
    let environment = appEnvironment
    Haptics.lightTap()
    respondingPermission = request.requestID
    respondingOption = option
    Task {
      let failure = await environment.respondToPermission(
        conversationID: conversationID,
        request: request.requestID,
        option: option.id
      )
      respondingPermission = nil
      respondingOption = nil
      if let failure, !failure.likelyApplied {
        noticeText = failure.userMessage
      }
    }
  }

  private func runTurn(
    _ request: ChatRequest, options: SessionRunner.TurnOptions, server: ServerConfig
  ) {
    let environment = appEnvironment
    Task {
      do {
        try await environment.runTurn(request, in: conversationID, server: server, options: options)
      } catch let runnerError as SessionRunner.RunnerError {
        noticeText = runnerError.userMessage
      } catch let refusal as AppEnvironment.CloudModelsOff {
        noticeText = refusal.userMessage
      } catch {
        noticeText = String(
          localized: "Couldn't start the request. Try again.",
          comment: "Shown when a chat turn could not start.")
      }
    }
    lastUsedServerID = server.id.rawValue
    lastUsedModelID = request.model
  }

  private struct SealCheck: Equatable {
    let conversation: ConversationID
    let opened: Bool
  }

  private func refreshSealWarning() async {
    let conversations = appEnvironment.conversations
    let id = conversationID
    let label = await Task.detached(priority: .utility) {
      guard let report = try? conversations.sealReport(for: id) else { return String?.none }
      return RecordSealCheck.label(report.state, report.signature)
    }.value
    sealWarning = label
  }

  private var effectiveSystemPrompt: String? {
    appEnvironment.systemPrompt(for: conversationID)
  }

  private var routeIsPinnedToThisConversation: Bool {
    conversationPinsRoute(serverId: record?.serverId?.rawValue, modelId: record?.modelId)
  }

  private static let transcriptEnd = "transcript-end"
  private static let readingMeasure: CGFloat = 720

  private func scrollToEnd(_ proxy: ScrollViewProxy) {
    proxy.scrollTo(Self.transcriptEnd, anchor: .bottom)
  }

  private func resolveSendContext() -> (server: ServerConfig, model: String)? {
    let servers = (try? appEnvironment.servers.chatServers()) ?? []
    guard !servers.isEmpty else {
      composerNotice = ComposerNotice(
        text: String(
          localized:
            "Add a server in Settings before chatting: your Whelk Server first, or a model server you run.",
          comment: "Shown when somebody sends a message and no server is configured."),
        action: .addServer)
      return nil
    }
    guard
      let route = appEnvironment.conversationRoute(server: record?.serverId, model: record?.modelId)
    else {
      let named =
        record?.serverId.flatMap { id in servers.first { $0.id == id } }
        ?? ModelRouter.preferredServer(among: servers) ?? servers[0]
      composerNotice = ComposerNotice(
        text: String(
          localized: "\(named.name) has no model yet. Choose one to start.",
          comment:
            "Shown when a named server has no known model. The placeholder is the server name."
        ),
        action: .chooseModel)
      return nil
    }
    return route
  }

  private func noModelServerName() -> String? {
    let servers = (try? appEnvironment.servers.chatServers()) ?? []
    guard !servers.isEmpty,
      appEnvironment.conversationRoute(server: record?.serverId, model: record?.modelId) == nil
    else { return nil }
    let named =
      record?.serverId.flatMap { id in servers.first { $0.id == id } }
      ?? ModelRouter.preferredServer(among: servers) ?? servers[0]
    return named.name
  }

  private func noModelKnownError(serverName: String) -> SessionError {
    let args = ["server": serverName]
    return SessionError(
      code: .unknown,
      message: SessionError.sentence(for: .noModelKnown, arguments: args)
        ?? SessionError.sentence(for: .noModelKnown),
      messageKey: .noModelKnown,
      messageArgs: args)
  }

  private func recordNoModelKnown(typed: String, attachments: [MessageAttachment]) {
    guard let serverName = noModelServerName() else { return }
    let wasEmpty = transcript.messages.isEmpty
    let userMessageID = MessageID.generate()
    let events: [SessionEvent] = [
      .messageStart(MessageStart(messageID: userMessageID, role: .user, supersedes: nil)),
      .messageDelta(MessageDelta(messageID: userMessageID, text: typed)),
      .messageEnd(MessageEnd(messageID: userMessageID, stopReason: .natural)),
      .error(noModelKnownError(serverName: serverName)),
      .done(Done()),
    ]
    try? appEnvironment.conversations.appendBatch(events, to: conversationID)
    composerDraft.clear()
    if wasEmpty {
      try? appEnvironment.conversations.setTitle(
        newConversationTitle(text: typed, attachments: attachments), id: conversationID)
    }
    reloadAttachments()
  }

  private var permissionHost: String? {
    // The tool runs on the agent host, which is what the card must name; the
    // chat binding is a different machine the moment two rows coexist.
    if let agentHost = record?.agentHost, let url = URL(string: agentHost) {
      let host = url.host ?? agentHost
      return host + (url.port.map { ":\($0)" } ?? "")
    }
    let servers = (try? appEnvironment.servers.servers()) ?? []
    guard let server = record?.serverId.flatMap({ id in servers.first { $0.id == id } })
    else { return nil }
    guard let host = server.baseURL.host else { return server.name }
    let hostPort = host + (server.baseURL.port.map { ":\($0)" } ?? "")
    return host == server.name ? hostPort : "\(server.name) · \(hostPort)"
  }

  private var showsMoveOffer: Bool {
    MoveOffer.shows(
      answeredByCloud: conversationIsCloud && !transcript.isStreaming
        && transcript.messages.last?.role == .assistant,
      servers: servers.map(\.kind),
      dismissed: appEnvironment.moveOfferDismissed)
  }

  private var conversationIsCloud: Bool {
    if let answer = appEnvironment.answeredUpstream[conversationID] {
      return answer.cloud
    }
    guard let server = resolvedOpeningServer else { return false }
    if server.kind.isCloud { return true }

    let model = record?.modelId ?? server.defaultModel ?? lastUsedModelID
    guard let model, !model.isEmpty else { return false }
    return server.cachedModels.first { $0.id == model }?.resolvedExposure == .cloud
  }

  private var resolvedOpeningServer: ServerConfig? {
    OpeningRoute.server(
      bound: record?.serverId, lastUsed: lastUsedServerID, in: servers)
  }

  private var openingRoute: String {
    OpeningRoute.sentence(
      armedAt: isAgentConversation
        ? ArmedLabel.components(
          host: record?.agentHost, harness: record?.agentHarness?.rawValue,
          workspace: record?.agentWorkspace)
        : nil,
      server: resolvedOpeningServer,
      boundModel: record?.modelId,
      lastUsedModel: lastUsedModelID,
      automaticRouting: automaticRoutingApplies(
        settingIsAutomatic: automaticRouting, conversationPinned: routeIsPinnedToThisConversation),
      onlyOnDevice: RoutingPreference.stored(routingPreferenceRaw) == .alwaysOnDevice,
      isArmed: isAgentConversation)
  }
}

enum OpeningRoute {
  static func server(
    bound: ServerID?, lastUsed: String?, in servers: [ServerConfig]
  ) -> ServerConfig? {
    bound.flatMap { id in servers.first { $0.id == id } }
      ?? lastUsed.flatMap { raw in servers.first { $0.id.rawValue == raw } }
      ?? ModelRouter.preferredServer(among: servers)
      ?? servers.first
  }

  static func sentence(
    armedAt: String?, server: ServerConfig?, boundModel: String?,
    lastUsedModel: String?, automaticRouting: Bool, onlyOnDevice: Bool = false,
    isArmed: Bool = false
  ) -> String {
    if isArmed || armedAt != nil {
      guard let armedAt else {
        return String(
          localized: "This conversation answers here.",
          comment:
            "Shown on an empty conversation backed by a server when the host and harness are not known."
        )
      }
      return String(
        localized: "\(armedAt) answers here.",
        comment:
          "Shown on an empty conversation backed by a server. The value names the host, harness and workspace."
      )
    }
    guard let server else {
      return String(
        localized: "Add a server in Settings, and this conversation has somewhere to go.",
        comment: "Shown on an empty conversation when no server is configured yet."
      )
    }
    if automaticRouting {
      return String(
        localized: "Automatic routing picks where this goes when you send.",
        comment: "Shown on an empty conversation while automatic routing is on."
      )
    }
    if onlyOnDevice, server.kind != .onDevice {
      return String(
        localized:
          "Turns are set to stay on this device, and this conversation is not pointed at an on-device model.",
        comment:
          "Shown on an empty conversation when the on-device-only preference cannot be met by the resolved row."
      )
    }
    let model = boundModel ?? server.defaultModel ?? lastUsedModel ?? server.cachedModels.first?.id
    guard let model else {
      return String(
        localized:
          "\(server.name) has no model yet. Choose one to start.",
        comment: "Shown on an empty conversation when the server has no model list yet."
      )
    }
    return String(
      localized: "\(model) on \(server.name) answers here.",
      comment: "Shown on an empty conversation. The first name is a model's, the second a server's."
    )
  }
}

private struct ScrollToEndButton: View {
  let visible: Bool
  let action: () -> Void

  var body: some View {
    Button(action: action) {
      Image(systemName: "chevron.down")
        .font(.system(size: 15, weight: .semibold))
        .foregroundStyle(WhelkColor.accent)
        .frame(width: 40, height: 40)
        .background(WhelkColor.surface, in: Circle())
        .overlay(Circle().strokeBorder(WhelkColor.hairline, lineWidth: 1))
    }
    .buttonStyle(.plain)
    .padding(16)
    .opacity(visible ? 1 : 0)
    .allowsHitTesting(visible)
    .accessibilityHidden(!visible)
    .animation(.easeInOut(duration: 0.15), value: visible)
    .accessibilityLabel(
      String(
        localized: "Scroll to the latest message",
        comment:
          "Accessibility label of the button that scrolls the transcript to its newest message."
      )
    )
    .accessibilityIdentifier("scroll-to-end-button")
  }
}

private struct EmptyTranscriptNotice: View {
  let route: String
  let hasServer: Bool

  var body: some View {
    ContentUnavailableView {
      Label {
        SwiftUI.Text("Nothing on the record yet.")
          .font(WhelkFont.display(24))
          .foregroundStyle(WhelkColor.foreground)
      } icon: {
        if hasServer {
          LogoMark(size: 56)
        } else {
          TuckFigure(width: 120)
        }
      }
    } description: {
      SwiftUI.Text(route)
    }
    .frame(maxWidth: .infinity)
    .accessibilityIdentifier("empty-transcript-notice")
  }
}

private struct WorkWorkspaceNotice: View {
  let workspace: String?
  let onSetUp: (() -> Void)?

  var body: some View {
    ContentUnavailableView {
      Label {
        SwiftUI.Text("Your Work session")
      } icon: {
        LogoMark(size: 56)
      }
    } description: {
      VStack(spacing: 8) {
        if let workspace, !workspace.isEmpty {
          SwiftUI.Text("The agent reads and writes files in this folder on your server:")
          SwiftUI.Text(workspace)
            .font(WhelkFont.data(14))
            .textSelection(.enabled)
        } else {
          SwiftUI.Text(
            "No folder yet. The agent answers and uses connectors, and reads or writes no files until you give it a workspace."
          )
        }
      }
    } actions: {
      if let onSetUp {
        Button("Point at a folder or clone a repo", action: onSetUp)
          .accessibilityIdentifier("work-workspace-setup")
      }
    }
    .frame(maxWidth: .infinity)
    .accessibilityIdentifier("work-workspace-notice")
  }
}

private struct TranscriptOpeningNotice: View {
  var body: some View {
    HStack(spacing: 8) {
      ProgressView()
      SwiftUI.Text("Opening this chat.")
        .font(WhelkFont.text(.footnote))
        .foregroundStyle(WhelkColor.foreground)
    }
    .frame(maxWidth: .infinity)
    .padding(.top, 24)
    .accessibilityIdentifier("transcript-opening")
  }
}

private struct MoveOfferBanner: View {
  var onAdd: () -> Void
  var onDismiss: () -> Void

  var body: some View {
    VStack(alignment: .leading, spacing: 8) {
      SwiftUI.Text(
        "A cloud provider answered this turn. Move to a model you run, on this device or on your network."
      )
      .font(WhelkFont.text(.caption))
      .foregroundStyle(WhelkColor.foreground)
      HStack(spacing: 16) {
        Button("Add Server", action: onAdd)
          .accessibilityIdentifier("move-offer-add")
        Button("Not now", action: onDismiss)
          .foregroundStyle(WhelkColor.secondary)
          .accessibilityIdentifier("move-offer-dismiss")
      }
      .font(WhelkFont.text(.caption))
    }
    .frame(maxWidth: .infinity, alignment: .leading)
    .padding(.horizontal, 12)
    .padding(.vertical, 8)
    .background(WhelkColor.surface)
    .overlay(alignment: .bottom) {
      Rectangle().fill(WhelkColor.hairlineEmphasis).frame(height: 1)
    }
    .accessibilityElement(children: .contain)
    .accessibilityIdentifier("move-offer")
  }
}

private struct CloudBadge: View {
  var upstream: String? = nil

  var body: some View {
    HStack(spacing: 6) {
      Image(systemName: "cloud")
        .foregroundStyle(WhelkColor.caution)
      if let upstream {
        SwiftUI.Text("Cloud model. This turn left your network, answered by \(upstream)")
      } else {
        SwiftUI.Text("Cloud model. This chat leaves your network")
      }
    }
    .font(WhelkFont.text(.caption))
    .foregroundStyle(WhelkColor.foreground)
    .padding(.horizontal, 12)
    .padding(.vertical, 6)
    .frame(maxWidth: .infinity)
    .background(WhelkColor.surface)
    .overlay(alignment: .bottom) {
      Rectangle().fill(WhelkColor.hairlineEmphasis).frame(height: 1)
    }
    .accessibilityIdentifier("cloud-badge")
  }
}

func permissionOptionBorder(_ option: PermissionOption, primary: Bool) -> Color {
  if option.kind == .deny { return WhelkColor.danger }
  return primary ? WhelkColor.accent : WhelkColor.hairlineEmphasis
}

private struct PermissionBanner: View {
  let request: PermissionRequest
  var host: String?
  var since: Date?
  var isResponding: Bool = false
  var respondingOption: PermissionOption?
  var onSelect: (PermissionOption) -> Void

  var body: some View {
    VStack(alignment: .leading, spacing: 10) {
      HStack(spacing: 6) {
        Image(systemName: iconName)
          .foregroundStyle(WhelkColor.accent)
          .accessibilityHidden(true)
        SwiftUI.Text(request.title)
          .font(WhelkFont.text(.callout).bold())
        Spacer(minLength: 8)
        if let since {
          WaitingIndicator(since: since)
        }
      }

      if let badge = request.reversibility?.badgeLabel {
        ReversibilityBadge(label: badge)
      }

      if let anchor = request.anchor {
        ApprovalAnchorCard(anchor: anchor)
      }

      requestDetail

      if !contextItems.isEmpty {
        VStack(alignment: .leading, spacing: 3) {
          ForEach(contextItems, id: \.symbol) { item in
            Label {
              SwiftUI.Text(item.text).font(WhelkFont.mono(.caption))
            } icon: {
              Image(systemName: item.symbol)
            }
            .font(WhelkFont.text(.caption))
            .foregroundStyle(WhelkColor.secondary)
            .lineLimit(1)
            .truncationMode(.middle)
          }
        }
      }

      if let scope = request.alwaysScope, !scope.isEmpty {
        SwiftUI.Text(
          "Allowing for this session covers \(SwiftUI.Text(scope.formatted(.list(type: .and))).monospaced())"
        )
        .font(WhelkFont.text(.caption))
        .foregroundStyle(WhelkColor.foreground)
      }

      if isResponding {
        HStack(spacing: 10) {
          Label {
            SwiftUI.Text(respondingOption?.label ?? request.title)
          } icon: {
            Image(
              systemName: respondingOption?.kind == .deny
                ? "xmark.circle.fill" : "checkmark.circle.fill")
          }
          .font(WhelkFont.text(.footnote).bold())
          .foregroundStyle(respondingOption?.kind == .deny ? WhelkColor.danger : WhelkColor.accent)
          .accessibilityIdentifier("permission-chosen")
          ProgressView().controlSize(.small)
        }
      } else {
        let shortcuts = permissionShortcuts(for: request.options)
        let primaryID = request.options.first { $0.kind == .allow }?.id
        VStack(spacing: 6) {
          ForEach(request.options) { option in
            Button {
              onSelect(option)
            } label: {
              PermissionOptionLabel(option: option, primary: option.id == primaryID)
            }
            .buttonStyle(.plain)
            .keyboardShortcut(shortcuts[option.id])
          }
        }
      }
    }
    .padding(.vertical, 12)
    .padding(.trailing, 12)
    .padding(.leading, 14)
    .frame(maxWidth: .infinity, alignment: .leading)
    .glassSurface(in: Rectangle())
    .overlay(alignment: .leading) {
      Rectangle().fill(WhelkColor.accent).frame(width: 2)
    }
    .accessibilityElement(children: .contain)
    .accessibilityIdentifier("permission-banner")
  }

  @ViewBuilder private var requestDetail: some View {
    if isDiff, let detail = request.detail, PatchText.looksLikeDiff(detail) {
      VStack(alignment: .leading, spacing: 6) {
        if let patterns = request.patterns, !patterns.isEmpty {
          pathList(patterns)
        }
        ScrollView([.horizontal, .vertical], showsIndicators: false) {
          PatchText(patch: detail)
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(10)
        }
        .frame(maxHeight: 240)
        .ledgerCard()
      }
    } else if let patterns = request.patterns, !patterns.isEmpty {
      pathList(patterns)
    } else if let detail = request.detail {
      SwiftUI.Text(detail)
        .font(WhelkFont.mono(.footnote))
        .foregroundStyle(WhelkColor.secondary)
        .lineLimit(4)
    }
  }

  @ViewBuilder private func pathList(_ patterns: [String]) -> some View {
    ScrollView(.horizontal, showsIndicators: false) {
      VStack(alignment: .leading, spacing: 2) {
        ForEach(Array(patterns.enumerated()), id: \.offset) { _, pattern in
          SwiftUI.Text(highlighted(pattern))
            .font(WhelkFont.mono(.footnote))
            .textSelection(.enabled)
        }
      }
      .frame(maxWidth: .infinity, alignment: .leading)
      .padding(10)
    }
    .ledgerCard()
  }

  private func highlighted(_ pattern: String) -> AttributedString {
    isShell
      ? CodeHighlighter.highlight(pattern, language: "bash")
      : AttributedString(pattern)
  }

  private var isShell: Bool {
    switch request.kind {
    case "bash", "shell", "command": true
    default: false
    }
  }

  private var isDiff: Bool {
    switch request.kind {
    case "edit", "write", "patch": true
    default: false
    }
  }

  private var iconName: String {
    switch request.kind {
    case "bash", "shell", "command": "terminal"
    case "edit", "write", "patch": "pencil"
    case "read": "doc.text"
    case "webfetch", "fetch", "web", "egress": "globe"
    default: "hand.raised.fill"
    }
  }

  private var contextItems: [(symbol: String, text: String)] {
    var items: [(String, String)] = []
    if let host, !host.isEmpty { items.append(("server.rack", host)) }
    if let agent = request.agent, !agent.isEmpty { items.append(("cpu", agent)) }
    if let cwd = request.workingDirectory, !cwd.isEmpty { items.append(("folder", cwd)) }
    return items
  }
}

private struct WaitingIndicator: View {
  let since: Date

  private static let quietWindow: TimeInterval = 20
  private static let stalledAfter: TimeInterval = 5 * 60

  var body: some View {
    TimelineView(.periodic(from: since, by: 1)) { context in
      let elapsed = max(0, context.date.timeIntervalSince(since))
      if elapsed >= Self.quietWindow {
        let stalled = elapsed >= Self.stalledAfter
        Label {
          SwiftUI.Text("Waiting \(Self.compactDuration(elapsed))")
        } icon: {
          Image(systemName: stalled ? "hourglass" : "clock")
        }
        .font(WhelkFont.text(.caption))
        .foregroundStyle(stalled ? WhelkColor.caution : WhelkColor.secondary)
        .accessibilityIdentifier("permission-waiting")
        .accessibilityLabel(
          stalled
            ? "Stalled. Waiting \(Self.compactDuration(elapsed)) for your decision"
            : "Waiting \(Self.compactDuration(elapsed)) for your decision")
      }
    }
  }

  static func compactDuration(_ seconds: TimeInterval) -> String {
    let total = Int(seconds)
    let units: Set<Duration.UnitsFormatStyle.Unit> =
      total < 60 ? [.seconds] : total < 3600 ? [.minutes] : [.hours, .minutes]
    return Duration.seconds(total).formatted(.units(allowed: units, width: .narrow))
  }
}

private struct FollowUpBubble: View {
  let prompt: QueuedPrompt
  let sending: Bool
  let attachments: [MessageAttachment]
  var onRetry: () -> Void
  var onCancel: () -> Void

  var body: some View {
    VStack(alignment: .trailing, spacing: 6) {
      if !prompt.text.isEmpty {
        SwiftUI.Text(prompt.text)
          .foregroundStyle(WhelkColor.foreground)
          .padding(.horizontal, 14)
          .padding(.vertical, 10)
          .frame(minWidth: 44)
          .background(WhelkColor.surface, in: RoundedRectangle(cornerRadius: 4))
          .overlay(
            RoundedRectangle(cornerRadius: 4)
              .strokeBorder(WhelkColor.hairline, lineWidth: 1)
          )
      }
      ForEach(attachments) { attachment in
        SwiftUI.Text(verbatim: attachment.filename ?? attachment.mimeType)
          .font(WhelkFont.data(11))
          .foregroundStyle(WhelkColor.secondary)
      }
      HStack(spacing: 10) {
        Image(systemName: prompt.state == .failed ? "exclamationmark.circle" : "clock")
          .foregroundStyle(prompt.state == .failed ? WhelkColor.caution : WhelkColor.secondary)
          .accessibilityHidden(true)
        SwiftUI.Text(status)
          .font(WhelkFont.text(.footnote))
          .foregroundStyle(WhelkColor.secondary)
        if prompt.state == .failed {
          Button("Retry", action: onRetry)
            .font(WhelkFont.text(.footnote).bold())
        }
        if prompt.state != .delivered, !sending {
          Button("Cancel", action: onCancel)
            .font(WhelkFont.text(.footnote))
        }
      }
    }
    .frame(maxWidth: .infinity, alignment: .trailing)
    .padding(.leading, 48)
    .accessibilityElement(children: .contain)
    .accessibilityIdentifier("follow-up-\(prompt.state.rawValue)")
  }

  private var status: String {
    switch prompt.state {
    case .failed:
      String(
        localized: "Not sent. Your server didn't take it.",
        comment: "Status under a queued message whose send failed.")
    case .delivered:
      String(
        localized: "Your server holds it. It runs after this turn.",
        comment: "Status under a message the Whelk Server queued for the next turn.")
    case .queued:
      String(
        localized: "Queued. It goes next.",
        comment: "Status under a message sent during a turn, before it goes.")
    }
  }
}

private struct QueuedPromptBanner: View {
  let prompt: QueuedPrompt
  let canAutoSend: Bool
  var onSendNow: () -> Void
  var onCancel: () -> Void

  var body: some View {
    VStack(alignment: .leading, spacing: 6) {
      HStack(spacing: 6) {
        Image(systemName: "clock")
          .foregroundStyle(WhelkColor.secondary)
        SwiftUI.Text(status)
          .font(WhelkFont.text(.footnote))
          .foregroundStyle(WhelkColor.secondary)
        Spacer()
        if canAutoSend {
          Button("Send now", action: onSendNow)
            .font(WhelkFont.text(.footnote).bold())
        }
        Button("Cancel", action: onCancel)
          .font(WhelkFont.text(.footnote))
      }
      SwiftUI.Text(prompt.text)
        .font(WhelkFont.text(.footnote))
        .lineLimit(3)
    }
    .padding(10)
    .glassSurface(in: RoundedRectangle(cornerRadius: 4))
    .accessibilityElement(children: .combine)
  }

  private var status: String {
    guard canAutoSend else {
      return String(
        localized:
          "Not sent. Whelk restarted before your server reopened, so ask again when you're ready.",
        comment: "Status for a queued prompt whose automatic send did not survive a relaunch."
      )
    }
    guard let readyAt = prompt.readyAt else {
      return String(
        localized: "Waiting to send. Your server didn't say when it reopens.",
        comment: "Status for a queued prompt when the server gave no reset time."
      )
    }
    return String(
      localized:
        "Sends at \(readyAt.formatted(date: .omitted, time: .shortened)), when your server reopens.",
      comment: "Status for a queued prompt; the placeholder is the local time it will send."
    )
  }
}

private struct BrokenSealBanner: View {
  let message: String
  var onKeepReading: () -> Void
  var onExport: () -> Void
  var onStartSealedCopy: () -> Void

  var body: some View {
    VStack(alignment: .leading, spacing: 8) {
      HStack(alignment: .firstTextBaseline, spacing: 8) {
        Image(systemName: "xmark.seal")
          .foregroundStyle(WhelkColor.caution)
        SwiftUI.Text(message)
          .font(WhelkFont.text(.footnote))
          .fixedSize(horizontal: false, vertical: true)
      }
      .accessibilityElement(children: .combine)
      SwiftUI.Text(RecordSealCheck.meaning)
        .font(WhelkFont.text(.footnote))
        .fixedSize(horizontal: false, vertical: true)
      ViewThatFits(in: .horizontal) {
        HStack(spacing: 16) { actions }
        VStack(alignment: .leading, spacing: 8) { actions }
      }
      .font(WhelkFont.text(.footnote).bold())
      .buttonStyle(.borderless)
    }
    .frame(maxWidth: .infinity, alignment: .leading)
    .padding(10)
    .glassSurface(in: RoundedRectangle(cornerRadius: 4))
    .accessibilityElement(children: .contain)
    .accessibilityIdentifier("broken-seal-banner")
  }

  @ViewBuilder private var actions: some View {
    Button("Keep reading", action: onKeepReading)
      .accessibilityIdentifier("broken-seal-keep-reading")
    Button("Export as is", action: onExport)
      .accessibilityIdentifier("broken-seal-export")
    Button("Start a new sealed chat from here", action: onStartSealedCopy)
      .accessibilityIdentifier("broken-seal-copy")
  }
}

private struct RouteOffer {
  var retryAt: Date?
  var continueOn: String?
  var continueIsCloud: Bool
  var onRetryLater: (Date) -> Void
  var onContinue: () -> Void
}

private struct TurnBannerFrame<Content: View>: View {
  var rule: Color
  @ViewBuilder var content: Content

  var body: some View {
    content
      .padding(.vertical, 10)
      .padding(.trailing, 10)
      .padding(.leading, 12)
      .frame(maxWidth: .infinity, alignment: .leading)
      .glassSurface(in: Rectangle())
      .overlay(alignment: .leading) {
        Rectangle().fill(rule).frame(width: 2)
      }
  }
}

private struct BannerButtonStyle: ButtonStyle {
  func makeBody(configuration: Configuration) -> some View {
    configuration.label
      .font(WhelkFont.text(.footnote).weight(.semibold))
      .foregroundStyle(WhelkColor.foreground)
      .padding(.horizontal, 10)
      .padding(.vertical, 5)
      .overlay(Rectangle().strokeBorder(WhelkColor.hairlineEmphasis, lineWidth: 1))
      .opacity(configuration.isPressed ? 0.6 : 1)
      .contentShape(Rectangle())
  }
}

private struct TurnErrorBanner: View {
  struct EnableConnector {
    let name: String
    let onEnable: () -> Void
  }

  let message: String
  var onRetry: (() -> Void)?
  var offer: RouteOffer?
  var enableConnector: EnableConnector?

  var body: some View {
    TurnBannerFrame(rule: WhelkColor.danger) {
      VStack(alignment: .leading, spacing: 10) {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
          Image(systemName: "exclamationmark.triangle.fill")
            .foregroundStyle(WhelkColor.danger)
            .accessibilityHidden(true)
          SwiftUI.Text(message)
            .font(WhelkFont.text(.footnote))
            .foregroundStyle(WhelkColor.foreground)
            .frame(maxWidth: .infinity, alignment: .leading)
          if let onRetry, offer == nil, enableConnector == nil {
            Button("Retry", action: onRetry)
              .buttonStyle(BannerButtonStyle())
              .accessibilityIdentifier("turn-error-retry")
          }
        }
        if let enableConnector {
          Button("Turn on \(enableConnector.name)", action: enableConnector.onEnable)
            .buttonStyle(BannerButtonStyle())
            .accessibilityIdentifier("turn-error-enable-connector")
        }
        if let offer, let onRetry {
          ViewThatFits(in: .horizontal) {
            HStack(spacing: 8) { offerButtons(offer, onRetry: onRetry) }
            VStack(alignment: .leading, spacing: 8) { offerButtons(offer, onRetry: onRetry) }
          }
        }
      }
    }
    .accessibilityElement(children: .contain)
    .accessibilityIdentifier("turn-error")
  }

  @ViewBuilder private func offerButtons(_ offer: RouteOffer, onRetry: @escaping () -> Void)
    -> some View
  {
    Button("Retry", action: onRetry)
      .buttonStyle(BannerButtonStyle())
      .accessibilityIdentifier("turn-error-retry")
    if let at = offer.retryAt {
      Button("Retry at \(at.formatted(date: .omitted, time: .shortened))") {
        offer.onRetryLater(at)
      }
      .buttonStyle(BannerButtonStyle())
      .accessibilityIdentifier("turn-error-retry-later")
    }
    if let name = offer.continueOn {
      Button(action: offer.onContinue) {
        HStack(spacing: 4) {
          if offer.continueIsCloud {
            Image(systemName: "cloud")
              .accessibilityHidden(true)
            SwiftUI.Text("Continue on \(name), a cloud model")
          } else {
            SwiftUI.Text("Continue on \(name)")
          }
        }
      }
      .buttonStyle(BannerButtonStyle())
      .accessibilityIdentifier("turn-error-continue")
    }
  }
}

private struct CancelledTurnBanner: View {
  var onRetry: () -> Void

  var body: some View {
    TurnBannerFrame(rule: WhelkColor.hairlineEmphasis) {
      HStack(alignment: .firstTextBaseline, spacing: 8) {
        Image(systemName: "stop.circle")
          .foregroundStyle(WhelkColor.secondary)
          .accessibilityHidden(true)
        SwiftUI.Text("You stopped this turn.")
          .font(WhelkFont.text(.footnote))
          .foregroundStyle(WhelkColor.foreground)
          .frame(maxWidth: .infinity, alignment: .leading)
        Button("Retry", action: onRetry)
          .buttonStyle(BannerButtonStyle())
          .accessibilityIdentifier("cancelled-turn-retry")
      }
    }
    .accessibilityElement(children: .contain)
    .accessibilityIdentifier("cancelled-turn")
  }
}

private struct RewindCheckpointSheet: View {
  let checkpoints: [WhelkHubAdapter.Checkpoint]
  var onSelect: (Int) -> Void

  @Environment(\.dismiss) private var dismiss

  var body: some View {
    NavigationStack {
      List {
        Section {
          ForEach(Array(checkpoints.enumerated()).reversed(), id: \.offset) { index, checkpoint in
            Button {
              onSelect(index)
            } label: {
              row(for: checkpoint)
            }
            .buttonStyle(.plain)
          }
        } header: {
          SwiftUI.Text("Rewinding discards changes made since the checkpoint.")
            .font(WhelkFont.ui(13))
            .foregroundStyle(WhelkColor.foreground)
            .textCase(nil)
        }
      }
      .navigationTitle("Rewind to checkpoint")
      #if os(iOS)
        .navigationBarTitleDisplayMode(.inline)
      #endif
      .toolbar {
        ToolbarItem(placement: .cancellationAction) {
          Button("Cancel") { dismiss() }
        }
      }
    }
    .frame(minWidth: 360, minHeight: 320)
  }

  private func row(for checkpoint: WhelkHubAdapter.Checkpoint) -> some View {
    VStack(alignment: .leading, spacing: 4) {
      SwiftUI.Text(checkpoint.label)
        .font(WhelkFont.ui(15))
        .foregroundStyle(WhelkColor.foreground)
        .multilineTextAlignment(.leading)
      SwiftUI.Text("Turn \(checkpoint.turn)")
        .font(WhelkFont.data(12))
        .foregroundStyle(WhelkColor.secondary)
    }
    .frame(maxWidth: .infinity, alignment: .leading)
    .contentShape(Rectangle())
  }
}
