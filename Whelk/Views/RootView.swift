import SwiftUI
import WhelkCore
import WhelkKit

struct RootView: View {
  @Environment(AppEnvironment.self) private var appEnvironment
  #if os(iOS)
    @Environment(\.horizontalSizeClass) private var horizontalSizeClass
  #endif
  @State private var panes = sessionPanesNew()
  @State private var foldSplit: Double?
  @State private var hasBookFold = false
  @State private var showSettings = false
  @State private var showProjects = false
  @State private var showArtifacts = false
  @State private var serverCount: Int?
  @State private var agentServerCount = 0
  @State private var columnVisibility: NavigationSplitViewVisibility = .automatic
  @State private var armMode: ArmConversationSheet.Mode?
  @State private var showHubSessions = false
  #if os(macOS)
    @Environment(\.openSettings) private var openSettings
  #endif
  @AppStorage(SettingsKeys.lastUsedServerID) private var lastUsedServerID: String?
  @AppStorage(SettingsKeys.lastUsedModelID) private var lastUsedModelID: String?
  @AppStorage(SettingsKeys.routingRules) private var routingRulesJSON = ""
  @AppStorage(SettingsKeys.completedSetupFlow) private var completedSetupFlow = false
  @AppStorage(SettingsKeys.firstRunLanded) private var firstRunLanded = false

  private var needsOnboarding: Bool {
    serverCount == 0 && !hasAgentServer
  }

  private var hasAgentServer: Bool { agentServerCount > 0 }

  private var selection: ConversationID? {
    get { panes.primary.map { ConversationID(rawValue: $0) } }
    nonmutating set { panes = sessionPanesSelect(panes: panes, id: newValue?.rawValue) }
  }

  private var selectionBinding: Binding<ConversationID?> {
    Binding(get: { selection }, set: { selection = $0 })
  }

  private var roomForTwo: Bool {
    #if os(macOS)
      true
    #else
      horizontalSizeClass == .regular || hasBookFold
    #endif
  }

  private var openBeside: ((ConversationID) -> Void)? {
    guard roomForTwo else { return nil }
    return { id in
      panes = sessionPanesOpenBeside(panes: panes, id: id.rawValue, foldSplit: foldSplit)
    }
  }

  private func forget(_ id: ConversationID) {
    panes = sessionPanesForget(panes: panes, id: id.rawValue)
  }

  private var hasChatServer: Bool {
    (serverCount ?? 0) > 0
  }

  var body: some View {
    Group {
      if needsOnboarding && !completedSetupFlow {
        SetupFlowView()
      } else {
        splitView
      }
    }
    .animation(.default, value: needsOnboarding)
    .animation(.default, value: completedSetupFlow)
    .task {
      await observeServerCount()
    }
    .task {
      await observeAgentServerCount()
    }
    .onChange(of: completedSetupFlow) { _, done in
      if done { Task { await landFirstRunIfNeeded() } }
    }
    .ledgerSheet(isPresented: pairingSheetBinding) {
      AddServerFlowView(initialCode: appEnvironment.pendingPairingBlob ?? "")
        .environment(appEnvironment)
    }
    .ledgerSheet(isPresented: seatInviteSheetBinding) {
      AddServerFlowView(initialSeat: appEnvironment.pendingSeatInvite)
        .environment(appEnvironment)
    }
    .ledgerSheet(item: watchSheetBinding) { watched in
      WatchSessionView(link: watched.link)
        .environment(appEnvironment)
    }
  }

  private var watchSheetBinding: Binding<WatchedLink?> {
    Binding(
      get: { appEnvironment.pendingWatchLink.map(WatchedLink.init) },
      set: { presented in
        if presented == nil { _ = appEnvironment.consumePendingWatchLink() }
      }
    )
  }

  private var pairingSheetBinding: Binding<Bool> {
    Binding(
      get: { appEnvironment.pendingPairingBlob != nil },
      set: { presented in
        if !presented { _ = appEnvironment.consumePendingPairingBlob() }
      }
    )
  }

  private var seatInviteSheetBinding: Binding<Bool> {
    Binding(
      get: { appEnvironment.pendingSeatInvite != nil },
      set: { presented in
        if !presented { _ = appEnvironment.consumePendingSeatInvite() }
      }
    )
  }

  private func observeAgentServerCount() async {
    do {
      let store = appEnvironment.servers
      for try await servers in store.observeAgentServers() {
        agentServerCount = servers.count
      }
    } catch {
    }
  }

  private func observeServerCount() async {
    do {
      let store = appEnvironment.servers
      for try await servers in store.observeChatServers() {
        serverCount = servers.count
        await appEnvironment.refreshChatReadiness()
      }
    } catch {
      serverCount = nil
    }
  }

  static let sidebarMinWidth: CGFloat = 220
  static let sidebarIdealWidth: CGFloat = 280
  static let sidebarMaxWidth: CGFloat = 420

  private var sidebarColumn: some View {
    #if os(macOS)
      VStack(spacing: 0) {
        ConversationListView(
          selection: selectionBinding, openBeside: openBeside, forget: forget)
        Rectangle()
          .fill(WhelkColor.hairlineEmphasis)
          .frame(height: 1)
        sidebarActions
      }
      .background(WhelkColor.surface)
    #else
      ConversationListView(
        selection: selectionBinding, openBeside: openBeside, forget: forget,
        waitingInSidebar: horizontalSizeClass == .regular)
    #endif
  }

  #if os(macOS)
    private var sidebarActions: some View {
      HStack(spacing: 2) {
        Button {
          startNew()
        } label: {
          Label("New Chat", systemImage: "square.and.pencil")
        }
        .help(hasChatServer ? "New Chat (⌘N)" : "Add a workspace (⌘N)")
        .accessibilityLabel(
          hasChatServer
            ? String(
              localized: "New chat",
              comment: "The VoiceOver label of the button that starts a new chat.")
            : ArmConversationSheet.entryPointLabel
        )
        .accessibilityIdentifier("new-chat-button")

        Spacer(minLength: 0)

        Button {
          showProjects = true
        } label: {
          Label("Projects", systemImage: "folder")
        }
        .help("Projects")
        .accessibilityLabel("Projects")
        .accessibilityIdentifier("projects-button")

        Button {
          showArtifacts = true
        } label: {
          Label("Artifacts", systemImage: "square.on.square")
        }
        .help("Artifacts")
        .accessibilityLabel("Artifacts")
        .accessibilityIdentifier("artifacts-button")
      }
      .labelStyle(.iconOnly)
      .buttonStyle(.borderless)
      .font(WhelkFont.system(.title2))
      .frame(height: 32)
      .padding(.horizontal, 10)
      .padding(.vertical, 6)
    }

    @ToolbarContentBuilder private var collapsedSidebarActions: some ToolbarContent {
      if columnVisibility == .detailOnly {
        ToolbarItem(placement: .navigation) {
          Button {
            startNew()
          } label: {
            Label("New Chat", systemImage: "square.and.pencil")
          }
          .help(hasChatServer ? "New Chat (⌘N)" : "Add a workspace (⌘N)")
          .accessibilityLabel(
            hasChatServer
              ? String(
                localized: "New chat",
                comment: "The VoiceOver label of the button that starts a new chat.")
              : ArmConversationSheet.entryPointLabel
          )
          .accessibilityIdentifier("new-chat-button-collapsed")
        }
        ToolbarItemGroup(placement: .primaryAction) {
          Button {
            showProjects = true
          } label: {
            Label("Projects", systemImage: "folder")
          }
          .help("Projects")
          .accessibilityIdentifier("projects-button-collapsed")
          Button {
            showArtifacts = true
          } label: {
            Label("Artifacts", systemImage: "square.on.square")
          }
          .help("Artifacts")
          .accessibilityIdentifier("artifacts-button-collapsed")
        }
      }
    }
  #endif

  private var splitView: some View {
    NavigationSplitView(columnVisibility: $columnVisibility) {
      sidebarColumn
        .navigationTitle("Whelk")
        #if os(iOS)
          .navigationBarTitleDisplayMode(.inline)
        #endif
        .navigationSplitViewColumnWidth(
          min: Self.sidebarMinWidth,
          ideal: Self.sidebarIdealWidth,
          max: Self.sidebarMaxWidth
        )
        .toolbar {
          #if os(iOS)
            ToolbarItem(placement: .leading) {
              Button {
                showSettings = true
              } label: {
                Label("Settings", systemImage: "gearshape")
              }
              .accessibilityLabel("Settings")
            }
          #endif
          syncIndicatorItem
          #if os(iOS)
            ToolbarItem(placement: .primaryAction) {
              Button {
                showProjects = true
              } label: {
                Label("Projects", systemImage: "folder")
              }
              .accessibilityLabel("Projects")
              .accessibilityIdentifier("projects-button")
            }
            ToolbarItem(placement: .primaryAction) {
              Button {
                showArtifacts = true
              } label: {
                Label("Artifacts", systemImage: "square.on.square")
              }
              .accessibilityLabel("Artifacts")
              .accessibilityIdentifier("artifacts-button")
            }
          #endif
          #if os(iOS)
            ToolbarItem(placement: .bottomBar) {
              Menu {
                newConversationItems
              } label: {
                Label("New Chat", systemImage: "square.and.pencil")
              } primaryAction: {
                startNew()
              }
              .iOSNewChatShortcut()
              .accessibilityLabel(
                hasChatServer
                  ? String(
                    localized: "New chat",
                    comment: "The VoiceOver label of the button that starts a new chat.")
                  : ArmConversationSheet.entryPointLabel)
            }
          #endif
        }
    } detail: {
      SessionPanesView(panes: $panes, foldSplit: $foldSplit, roomForTwo: roomForTwo) {
        ContentUnavailableView {
          Label {
            Text("No Chat Selected")
          } icon: {
            LogoMark(size: 72)
              .onTapGesture { startNew() }
              .contextMenu { newConversationItems }
              .accessibilityAddTraits(.isButton)
              .accessibilityLabel("Start a chat")
          }
        } description: {
          Text("Pick a chat, or press ⌘N to start one.")
        }
      }
      #if os(macOS)
        .toolbar { collapsedSidebarActions }
      #endif
    }
    .onGeometryChange(for: Bool.self) { proxy in
      FlexMode.paneSplit(in: proxy) != nil
    } action: { fold in
      hasBookFold = fold
    }
    #if os(iOS)
      .ledgerSheet(isPresented: $showSettings) {
        SettingsView().environment(appEnvironment)
      }
    #endif
    .ledgerSheet(isPresented: $showArtifacts) {
      NavigationStack {
        ArtifactGalleryView { conversationID in
          showArtifacts = false
          selection = conversationID
        }
        .environment(appEnvironment)
        .toolbar {
          ToolbarItem(placement: .cancellationAction) {
            Button("Done") { showArtifacts = false }
          }
        }
      }
    }
    .ledgerSheet(isPresented: $showProjects) {
      ProjectsView(onNewChat: { projectID in
        showProjects = false
        newConversation(projectID: projectID)
      })
      .environment(appEnvironment)
    }
    .ledgerSheet(item: $armMode) { mode in
      ArmConversationSheet(mode: mode) { conversationID in
        selection = conversationID
      }
      .environment(appEnvironment)
    }
    .ledgerSheet(isPresented: $showHubSessions) {
      HubSessionsView { conversationID in
        showHubSessions = false
        selection = conversationID
      }
      .environment(appEnvironment)
    }
    .onChange(of: appEnvironment.newChatCommand) { startNew() }
    .onChange(of: appEnvironment.conversationToOpen) {
      if let id = appEnvironment.consumeConversationToOpen() {
        selection = id
      }
    }
    .onChange(of: appEnvironment.newWorkCommand) { armMode = .create }
    .onChange(of: appEnvironment.openBesideCommand) {
      guard roomForTwo else { return }
      panes = sessionPanesOpenPreviousBeside(panes: panes, foldSplit: foldSplit)
    }
    .onChange(of: appEnvironment.settingsCommand) {
      #if os(macOS)
        openSettings()
      #else
        showSettings = true
      #endif
    }
  }

  private func startNew() {
    // Before the roster has been read once, there is nothing to offer yet.
    guard serverCount != nil else { return }
    if hasChatServer { newConversation() } else { armMode = .create }
  }

  private func landFirstRunIfNeeded() async {
    guard completedSetupFlow, !firstRunLanded else { return }
    await appEnvironment.recordOpened()
    let count = (try? appEnvironment.conversations.conversations().count) ?? 0
    if count > 0 {
      firstRunLanded = true
      return
    }
    guard selection == nil else { return }
    firstRunLanded = true
    guard let record = await appEnvironment.openingConversation(task: .general) else {
      firstRunLanded = false
      return
    }
    appEnvironment.presentStarter(AppEnvironment.firstRunExample, for: record.id)
    selection = record.id
  }

  @ToolbarContentBuilder private var syncIndicatorItem: some ToolbarContent {
    ToolbarItem(placement: .automatic) {
      SyncStatusIndicator()
    }
    .sharedBackgroundVisibility(.hidden)
  }

  @ViewBuilder private var newConversationItems: some View {
    if hasChatServer {
      Button {
        newConversation(task: .general)
      } label: {
        Label("New Chat", systemImage: RouterTask.general.symbolName)
      }
      ForEach(pinnedNonGeneralTasks) { task in
        Button {
          newConversation(task: task)
        } label: {
          Label("New \(task.displayName) Chat", systemImage: task.symbolName)
        }
      }
    }
    if hasAgentServer {
      Button {
        armMode = .create
      } label: {
        Label("Add a workspace…", systemImage: "hammer")
      }
      .accessibilityLabel(ArmConversationSheet.entryPointLabel)
      Button {
        showHubSessions = true
      } label: {
        Label("Sessions on your server", systemImage: "square.stack.3d.up")
      }
    }
  }

  private var pinnedNonGeneralTasks: [RouterTask] {
    let pinned = Set(decodeRoutingRules(json: routingRulesJSON).map(\.task))
    return RouterTask.allCases.filter { $0 != .general && pinned.contains($0) }
  }

  private func newConversation(task: RouterTask = .general, projectID: ProjectID? = nil) {
    let environment = appEnvironment
    Task { @MainActor in
      guard let record = await environment.openingConversation(task: task, projectID: projectID)
      else {
        // New Chat must never do nothing. If a chat could not be opened, send
        // the person to the server flow instead of leaving a dead button.
        armMode = .create
        return
      }
      selection = record.id
    }
  }
}
