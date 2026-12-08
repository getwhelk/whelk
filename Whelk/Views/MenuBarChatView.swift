#if os(macOS)
  import SwiftUI
  import WhelkKit

  struct MenuBarChatView: View {
    @Environment(AppEnvironment.self) private var appEnvironment
    @Environment(\.openSettings) private var openSettings
    @AppStorage(SettingsKeys.menuBarConversationID) private var storedID = ""
    @AppStorage(SettingsKeys.routingRules) private var routingRulesJSON = ""
    @AppStorage(SettingsKeys.lastUsedServerID) private var lastUsedServerID: String?
    @AppStorage(SettingsKeys.lastUsedModelID) private var lastUsedModelID: String?

    private enum Panel {
      case loading
      case ready(ConversationID)
      case noServer
      case failed
    }

    @State private var panel: Panel = .loading

    var body: some View {
      VStack(spacing: 0) {
        header
        Rectangle()
          .fill(WhelkColor.hairlineEmphasis)
          .frame(height: 1)
        content
      }
      .frame(width: 420, height: 560)
      .glassSurface(in: Rectangle())
      .task { load() }
      .onReceive(NotificationCenter.default.publisher(for: .whelkMenuBarPanelDidOpen)) { _ in
        load()
      }
    }

    @ViewBuilder private var content: some View {
      switch panel {
      case .loading:
        ProgressView().frame(maxWidth: .infinity, maxHeight: .infinity)
      case .ready(let conversationID):
        NavigationStack {
          ChatView(conversationID: conversationID)
            .environment(appEnvironment)
        }
      case .noServer:
        info("No server yet", "Add a server in Settings to start a quick chat.") {
          Button("Open Settings") { openSettings() }
          Button("Check Again", action: load)
        }
      case .failed:
        info("Couldn't start a chat", "Something went wrong creating the conversation.") {
          Button("Try Again", action: load)
        }
      }
    }

    private var header: some View {
      HStack(spacing: 8) {
        Label("Quick Chat", systemImage: "bubble.left.and.text.bubble.right")
          .font(WhelkFont.text(.headline))
          .foregroundStyle(WhelkColor.foreground)
        Spacer()
        Button {
          newChat()
        } label: {
          Image(systemName: "square.and.pencil")
        }
        .buttonStyle(.borderless)
        .help("Start a new quick chat")
        .accessibilityLabel("New quick chat")
      }
      .padding(.horizontal, 12)
      .padding(.vertical, 8)
    }

    private func info(
      _ title: LocalizedStringKey, _ message: LocalizedStringKey,
      @ViewBuilder actions: () -> some View
    )
      -> some View
    {
      ContentUnavailableView {
        Label(title, systemImage: "bubble.left.and.text.bubble.right")
      } description: {
        Text(message)
      } actions: {
        actions()
      }
    }

    private func load() {
      if case .ready = panel { return }
      guard hasChatServer else {
        panel = .noServer
        return
      }
      if !storedID.isEmpty,
        let existing = try? appEnvironment.conversations.conversation(id: ConversationID(storedID))
      {
        panel = .ready(existing.id)
        return
      }
      newChat()
    }

    private func newChat() {
      guard hasChatServer else {
        panel = .noServer
        return
      }
      let environment = appEnvironment
      Task { @MainActor in
        guard let record = await environment.openingConversation() else {
          panel = .failed
          return
        }
        storedID = record.id.rawValue
        panel = .ready(record.id)
      }
    }

    private var hasChatServer: Bool {
      !((try? appEnvironment.servers.chatServers()) ?? []).isEmpty
    }
  }
#endif
