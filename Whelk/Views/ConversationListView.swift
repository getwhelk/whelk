import SwiftUI
import WhelkCore
import WhelkKit

struct ConversationListView: View {
  static let sidebarInset: CGFloat = 12
  // List density, shared with Android (WhelkSpacing) and Linux (whelk.css) so a
  // list shows the same number of rows on every client (WHK-1652).
  static let listRowVertical: CGFloat = 8
  // A pre-typed value, so the dense row insets do not push the row's modifier
  // chain past the Swift type-checker's budget (WHK-1652).
  static let conversationRowInsets = EdgeInsets(
    top: 8, leading: 12, bottom: 8, trailing: 12
  )

  @Environment(AppEnvironment.self) private var appEnvironment
  @Binding var selection: ConversationID?
  let openBeside: ((ConversationID) -> Void)?
  let forget: (ConversationID) -> Void
  @State private var conversations: [ConversationRecord] = []
  @State private var searchText = ""
  @State private var answering: ConversationID?
  @State private var deleting: ConversationRecord?
  @State private var renaming: ConversationRecord?
  @State private var draftTitle = ""
  @State private var rowNotice: String?
  private enum RowNoticeKind { case fork, share }
  @State private var rowNoticeKind: RowNoticeKind = .fork
  private var rowNoticeTitle: String {
    switch rowNoticeKind {
    case .fork:
      return String(
        localized: "Couldn't fork", comment: "Alert title when forking a conversation failed.")
    case .share:
      return String(
        localized: "Couldn't share", comment: "Alert title when sharing a transcript failed.")
    }
  }
  @State private var agentStates: [ConversationID: AgentState] = [:]
  @State private var stateRefresh: Task<Void, Never>?
  @State private var messageHits = RecordSearch.Results()
  @State private var messageSearch: Task<Void, Never>?
  @State private var messageFold: Task<RecordSearch.Results, Error>?
  @State private var searchFailure: String?
  var waitingInSidebar = true
  @State private var waiting = WaitingForYou()
  @State private var showWaiting = false
  @State private var away = HubAway(finished: [], waiting: [], approvals: [], facts: [])

  struct AgentState: Equatable {
    var running: Bool
    var needsApproval: Bool
  }

  private func agentState(for record: ConversationRecord) -> AgentState {
    agentStates[record.id] ?? AgentState(running: false, needsApproval: false)
  }

  private func startExampleConversation() {
    let environment = appEnvironment
    Task { @MainActor in
      guard let record = await environment.openingConversation(task: .general) else { return }
      environment.presentStarter(AppEnvironment.firstRunExample, for: record.id)
      selection = record.id
    }
  }

  @ViewBuilder
  private func rowBackground(selected: Bool) -> some View {
    ZStack(alignment: .leading) {
      selected ? WhelkColor.background : WhelkColor.surface
      if selected {
        Rectangle()
          .fill(WhelkColor.accent)
          .frame(width: 2)
      }
    }
  }

  @ViewBuilder
  private func conversationRow(_ conversation: ConversationRecord) -> some View {
    ConversationRow(
      record: conversation,
      agentState: agentState(for: conversation)
    )
    .tag(conversation.id)
    .listRowInsets(Self.conversationRowInsets)
    .listRowBackground(rowBackground(selected: selection == conversation.id))
    .swipeActions(edge: .trailing, allowsFullSwipe: true) {
      Button(role: .destructive) {
        deleting = conversation
      } label: {
        Label("Delete", systemImage: "trash")
      }
      if agentState(for: conversation).needsApproval {
        Button {
          answering = conversation.id
        } label: {
          Label("Answer", systemImage: "hand.raised")
        }
        .tint(WhelkColor.seal)
      }
    }
    .swipeActions(edge: .leading) {
      Button {
        togglePin(conversation)
      } label: {
        Label(
          conversation.pinned ? "Unpin" : "Pin",
          systemImage: conversation.pinned ? "pin.slash" : "pin"
        )
      }
      .tint(WhelkColor.accent)
    }
    .contextMenu {
      if let openBeside, conversation.id != selection {
        Button {
          openBeside(conversation.id)
        } label: {
          Label("Open Beside", systemImage: "rectangle.split.2x1")
        }
        .accessibilityIdentifier("open-beside")
      }
      if agentState(for: conversation).needsApproval {
        Button {
          answering = conversation.id
        } label: {
          Label("Answer Approval", systemImage: "hand.raised")
        }
      }
      Button {
        togglePin(conversation)
      } label: {
        Label(
          conversation.pinned ? "Unpin" : "Pin",
          systemImage: conversation.pinned ? "pin.slash" : "pin"
        )
      }
      Button {
        draftTitle = conversation.title
        renaming = conversation
      } label: {
        Label("Rename", systemImage: "pencil")
      }
      Button {
        shareTranscript(conversation)
      } label: {
        Label("Share as Markdown", systemImage: "square.and.arrow.up")
      }
      Button {
        shareTranscriptJSON(conversation)
      } label: {
        Label("Share as JSON", systemImage: "square.and.arrow.up")
      }
      Button {
        forkWhole(conversation)
      } label: {
        Label("Fork", systemImage: "arrow.triangle.branch")
      }
      Button(role: .destructive) {
        deleting = conversation
      } label: {
        Label("Delete", systemImage: "trash")
      }
    }
  }

  private func scheduleStateRefresh() {
    guard stateRefresh == nil else { return }
    stateRefresh = Task {
      try? await Task.sleep(for: .milliseconds(400))
      stateRefresh = nil
      refreshAgentStates()
    }
  }

  private func refreshAgentStates() {
    var states: [ConversationID: AgentState] = [:]
    for record in conversations where record.mode == .work {
      let state = appEnvironment.activeAgentState(for: record.id)
      states[record.id] = AgentState(running: state.running, needsApproval: state.needsApproval)
    }
    agentStates = states
  }

  @MainActor
  private final class TitleFilterMemo {
    private var query: String?
    private var ids: [ConversationID] = []
    private var matching: Set<ConversationID> = []

    func matching(query: String, in conversations: [ConversationRecord]) -> Set<ConversationID> {
      let ids = conversations.map(\.id)
      if self.query == query, self.ids == ids {
        return matching
      }
      self.query = query
      self.ids = ids
      matching = Set(
        conversations
          .filter { titleMatches(title: $0.title, query: query) }
          .map(\.id)
      )
      return matching
    }
  }

  @State private var titleFilter = TitleFilterMemo()

  private func scheduleMessageSearch(for query: String) {
    messageSearch?.cancel()
    messageFold?.cancel()
    guard
      query.trimmingCharacters(in: .whitespacesAndNewlines).count
        >= RecordSearch.minimumQueryCharacters
    else {
      messageHits = RecordSearch.Results()
      searchFailure = nil
      return
    }
    let store = appEnvironment.conversations
    messageSearch = Task {
      try? await Task.sleep(for: .milliseconds(400))
      guard !Task.isCancelled else { return }
      let fold = Task.detached(priority: .userInitiated) {
        try RecordSearch.search(query: query, in: store)
      }
      messageFold?.cancel()
      messageFold = fold
      let answer = await fold.result
      guard !Task.isCancelled else { return }
      switch answer {
      case .success(let results):
        messageHits = results
        searchFailure = nil
      case .failure(is CancellationError):
        return
      case .failure:
        messageHits = RecordSearch.Results()
        searchFailure = String(
          localized: "The record could not be searched. Try again.",
          comment: "Shown in the sidebar when searching message text failed."
        )
      }
    }
  }

  private var filtered: [ConversationRecord] {
    var result = conversations
    if !searchText.isEmpty {
      let matching = titleFilter.matching(query: searchText, in: conversations)
      result = result.filter { matching.contains($0.id) }
    }
    return result
  }

  private var sections: [ConversationDayGrouping.Section] {
    ConversationDayGrouping.sections(for: filtered, now: Date())
  }

  private var conversationMasthead: some View {
    HStack(alignment: .firstTextBaseline, spacing: 8) {
      Text("Chats")
        .font(WhelkFont.title(26))
        .foregroundStyle(WhelkColor.foreground)
      Text("\(conversations.count)")
        .font(WhelkFont.data(13))
        .foregroundStyle(WhelkColor.secondary)
        .accessibilityLabel(Text("\(conversations.count) chats"))
      Spacer(minLength: 0)
    }
    .listRowInsets(
      EdgeInsets(top: 6, leading: Self.sidebarInset, bottom: 2, trailing: Self.sidebarInset)
    )
    .listRowBackground(WhelkColor.surface)
    .listRowSeparator(.hidden)
    .accessibilityAddTraits(.isHeader)
    .accessibilityIdentifier("conversation-masthead")
  }

  @ViewBuilder
  private var messagesSection: some View {
    if !messageHits.hits.isEmpty || searchFailure != nil || messageHits.truncated {
      Section {
        if let failure = searchFailure {
          Text(failure)
            .font(WhelkFont.ui(13))
            .foregroundStyle(WhelkColor.danger)
            .listRowBackground(WhelkColor.surface)
        }
        ForEach(messageHits.hits) { hit in
          Button {
            selection = hit.conversationID
          } label: {
            SearchHitRow(hit: hit)
          }
          .buttonStyle(.plain)
          .listRowBackground(WhelkColor.surface)
        }
        if messageHits.truncated {
          Text(
            "Searched the \(RecordSearch.conversationCeiling) most recent conversations."
          )
          .font(WhelkFont.ui(12))
          .foregroundStyle(WhelkColor.secondary)
          .listRowBackground(WhelkColor.surface)
        }
      } header: {
        Text("Messages").ledgerSectionLabel()
      }
    }
  }

  @ViewBuilder
  private var waitingSection: some View {
    if waitingInSidebar {
      if !waiting.entries.isEmpty {
        Section {
          ForEach(waiting.entries) { entry in
            Button {
              answering = entry.conversationID
            } label: {
              WaitingRow(entry: entry)
            }
            .buttonStyle(.plain)
            .listRowBackground(WhelkColor.surface)
            .accessibilityIdentifier("waiting-row")
          }
        } header: {
          Text("Waiting for you").ledgerSectionLabel()
        }
      }
    } else if !waiting.entries.isEmpty {
      Button {
        showWaiting = true
      } label: {
        HStack(spacing: 10) {
          Image(systemName: "hand.raised.fill")
            .foregroundStyle(waiting.entries.isEmpty ? WhelkColor.secondary : WhelkColor.accent)
            .accessibilityHidden(true)
          Text("Waiting for you")
            .font(WhelkFont.ui(15))
            .foregroundStyle(WhelkColor.foreground)
          Spacer(minLength: 0)
          Text("\(waiting.entries.count)")
            .font(WhelkFont.data(13))
            .foregroundStyle(WhelkColor.secondary)
          Image(systemName: "chevron.right")
            .font(WhelkFont.system(.footnote))
            .foregroundStyle(WhelkColor.secondary)
            .accessibilityHidden(true)
        }
        .contentShape(Rectangle())
      }
      .buttonStyle(.plain)
      .listRowBackground(WhelkColor.surface)
      .accessibilityLabel(Text("Waiting for you, \(waiting.entries.count)"))
      .accessibilityIdentifier("waiting-entry")
    }
  }

  private var awayItems: [(String, HubAwayItem)] {
    away.finished.map { ("Finished", $0) } + away.waiting.map { ("Waiting", $0) }
      + away.approvals.map { ("Approval", $0) } + away.facts.map { ("Fact", $0) }
  }

  @ViewBuilder
  private var awaySection: some View {
    if !awayItems.isEmpty {
      Section {
        ForEach(Array(awayItems.enumerated()), id: \.offset) { _, pair in
          let item = pair.1
          Button {
            openAway(item)
          } label: {
            VStack(alignment: .leading, spacing: 2) {
              Text(item.title)
                .font(WhelkFont.ui(15))
                .foregroundStyle(WhelkColor.foreground)
              Text(item.detail.isEmpty ? pair.0 : "\(pair.0) · \(item.detail)")
                .font(WhelkFont.ui(12))
                .foregroundStyle(WhelkColor.secondary)
            }
            .contentShape(Rectangle())
          }
          .buttonStyle(.plain)
          .listRowBackground(WhelkColor.surface)
          .accessibilityIdentifier("away-row")
        }
      } header: {
        Text("While you were away").ledgerSectionLabel()
      }
    }
  }

  private func openAway(_ item: HubAwayItem) {
    guard !item.link.isEmpty, !item.link.hasPrefix("[b:") else { return }
    if let id = try? appEnvironment.attachToAwaySession(id: item.link, title: item.title) {
      selection = id
    }
  }

  private func loadAway() async {
    guard appEnvironment.hubEndpoint() != nil else { return }
    let key = "whelk.away.lastSeen"
    let last = UserDefaults.standard.object(forKey: key) as? Double
    let since = last.map { Int64($0) }
    guard let summary = try? await appEnvironment.whileAway(since: since) else { return }
    away = summary
    UserDefaults.standard.set(Date().timeIntervalSince1970 * 1000, forKey: key)
  }

  @ViewBuilder
  private var daySections: some View {
    ForEach(sections) { section in
      Section {
        ForEach(section.records) { conversation in
          conversationRow(conversation)
        }
      } header: {
        Text(section.title).ledgerSectionLabel()
      }
    }
  }

  var body: some View {
    List(selection: $selection) {
      conversationMasthead
      SyncCircleInvite()
      awaySection
      waitingSection
      daySections
      messagesSection
    }
    .onChange(of: searchText) { _, query in
      scheduleMessageSearch(for: query)
    }
    #if os(macOS)
      .listStyle(.sidebar)
      .searchable(text: $searchText, placement: .sidebar, prompt: "Search")
    #else
      .listSectionSpacing(.compact)
      .searchable(
        text: $searchText,
        placement: .navigationBarDrawer(displayMode: .always),
        prompt: "Search conversations"
      )
    #endif
    .alert(
      "Delete \(deleting?.title ?? "")?",
      isPresented: Binding(
        get: { deleting != nil },
        set: { if !$0 { deleting = nil } }
      ),
      presenting: deleting
    ) { conversation in
      Button("Delete the chat", role: .destructive) {
        delete(conversation)
        deleting = nil
      }
      Button("Keep it", role: .cancel) { deleting = nil }
    } message: { conversation in
      let body = Text(
        "This deletes the conversation and every message in it from this device, and there is no undo here. If sync is on, your other devices and the sealed copy on your server keep it."
      )
      if conversation.mode == .work {
        body + Text("\n\n")
          + Text(
            "This conversation has a workspace. Deleting it here does not stop a turn already running on the server."
          )
      } else {
        body
      }
    }
    .alert(
      rowNoticeTitle,
      isPresented: Binding(
        get: { rowNotice != nil },
        set: { if !$0 { rowNotice = nil } }
      )
    ) {
      Button("OK", role: .cancel) { rowNotice = nil }
    } message: {
      Text(rowNotice ?? "")
    }
    .alert(
      "Rename this chat",
      isPresented: Binding(
        get: { renaming != nil },
        set: { if !$0 { renaming = nil } }
      )
    ) {
      TextField("What this conversation is about", text: $draftTitle)
      Button("Rename it") {
        rename(renaming, to: draftTitle)
        renaming = nil
      }
      Button("Cancel", role: .cancel) { renaming = nil }
    } message: {
      Text(
        "The title is how you find this conversation again. It changes nothing in the transcript.")
    }
    .scrollContentBackground(.hidden)
    .background(WhelkColor.surface)
    .tint(WhelkColor.background)
    .overlay {
      Group {
        if conversations.isEmpty {
          ContentUnavailableView {
            Label {
              Text("No Chats")
            } icon: {
              TuckFigure(width: 120)
            }
          } description: {
            Text("Start a chat and ask anything. Your record stays on this device.")
          } actions: {
            Button {
              startExampleConversation()
            } label: {
              Text("Start a chat")
            }
            .accessibilityIdentifier("empty-start-conversation")
          }
        } else if filtered.isEmpty {
          if messageHits.hits.isEmpty, searchFailure == nil, !messageHits.truncated {
            ContentUnavailableView.search(text: searchText)
              .accessibilityIdentifier("search-no-results")
              .allowsHitTesting(false)
          }
        }
      }
    }
    .task {
      await observeList()
    }
    .task {
      await loadAway()
    }
    .onChange(of: appEnvironment.activeTurnModels) {
      refreshAgentStates()
    }
    .ledgerSheet(item: $answering) { conversationID in
      ParkedApprovalSheet(conversationID: conversationID) { answering = nil }
        .environment(appEnvironment)
    }
    .ledgerSheet(isPresented: $showWaiting) {
      WaitingForYouView(
        waiting: waiting,
        onOpen: { conversationID in
          showWaiting = false
          selection = conversationID
        },
        onDismiss: { showWaiting = false }
      )
      .environment(appEnvironment)
    }
    .task(id: ObjectIdentifier(appEnvironment.conversations)) {
      await waiting.follow(appEnvironment.conversations)
    }
    .onChange(of: appEnvironment.waitingForYouCommand) {
      showWaiting = true
    }
  }

  private func observeList() async {
    do {
      let store = appEnvironment.conversations
      for try await list in store.observeConversations() {
        conversations = list
        scheduleStateRefresh()
      }
    } catch {
    }
  }

  private func delete(_ conversation: ConversationRecord) {
    forget(conversation.id)
    try? appEnvironment.conversations.deleteConversation(id: conversation.id)
  }

  private func rename(_ conversation: ConversationRecord?, to title: String) {
    guard let conversation else { return }
    let trimmed = title.trimmingCharacters(in: .whitespacesAndNewlines)
    guard !trimmed.isEmpty, trimmed != conversation.title else { return }
    try? appEnvironment.conversations.setTitle(trimmed, id: conversation.id)
  }

  private func togglePin(_ conversation: ConversationRecord) {
    try? appEnvironment.conversations.setPinned(!conversation.pinned, id: conversation.id)
  }

  private func shareTranscript(_ conversation: ConversationRecord) {
    let store = appEnvironment.conversations
    let id = conversation.id
    let title = conversation.title
    Task {
      if let sentence = await ShareSheet.shareMarkdown(
        from: store, conversationID: id, title: title
      ) {
        rowNoticeKind = .share
        rowNotice = sentence
      }
    }
  }

  private func shareTranscriptJSON(_ conversation: ConversationRecord) {
    let store = appEnvironment.conversations
    let id = conversation.id
    let title = conversation.title
    Task {
      if let sentence = await ShareSheet.shareJSON(
        from: store, conversationID: id, title: title
      ) {
        rowNoticeKind = .share
        rowNotice = sentence
      }
    }
  }

  private func forkWhole(_ conversation: ConversationRecord) {
    do {
      guard
        let last = try appEnvironment.conversations.transcript(for: conversation.id)
          .messages.last
      else {
        rowNoticeKind = .fork
        rowNotice = String(
          localized: "This conversation has no messages to fork yet.",
          comment: "Shown when someone forks a conversation that has no messages."
        )
        return
      }
      guard
        let fork = try appEnvironment.conversations.forkConversation(
          conversation.id,
          afterMessage: last.id
        )
      else {
        rowNotice = Self.forkRefusedByStore
        return
      }
      Haptics.success()
      appEnvironment.openConversation(fork.id)
    } catch is ForkRefused {
      rowNoticeKind = .fork
      rowNotice = String(
        localized: "That turn can't be forked yet. Wait for it to finish.",
        comment: "Shown when someone forks a conversation whose turn is still running."
      )
    } catch {
      rowNotice = Self.forkRefusedByStore
    }
  }

  private static var forkRefusedByStore: String {
    String(
      localized: "Couldn't fork this conversation. Try again.",
      comment: "Shown when the store refuses to fork a conversation."
    )
  }
}

private struct WaitingRow: View {
  let entry: WaitingEntry

  var body: some View {
    HStack(alignment: .top, spacing: 10) {
      Image(systemName: "hand.raised.fill")
        .foregroundStyle(WhelkColor.accent)
        .accessibilityHidden(true)
      VStack(alignment: .leading, spacing: 2) {
        Text(entry.sessionTitle)
          .font(WhelkFont.ui(14))
          .foregroundStyle(WhelkColor.foreground)
          .lineLimit(enlargedFrom: 1)
        Text(entry.label.title)
          .ledgerSectionLabel()
        Text(entry.request.title)
          .font(WhelkFont.ui(12))
          .foregroundStyle(WhelkColor.foreground)
          .lineLimit(enlargedFrom: 2)
      }
      Spacer(minLength: 0)
    }
    .contentShape(Rectangle())
    .accessibilityElement(children: .combine)
  }
}

private struct ConversationRow: View {
  let record: ConversationRecord
  let agentState: ConversationListView.AgentState

  private var statusGlyph: (symbol: String, color: Color, label: String)? {
    guard record.mode == .work else { return nil }
    if agentState.needsApproval {
      return (
        "hand.raised.fill",
        WhelkColor.accent,
        String(
          localized: "Waiting for you",
          comment: "VoiceOver label for an agent session parked on an approval."
        )
      )
    }
    if agentState.running {
      return (
        "circle.dotted",
        WhelkColor.work,
        String(
          localized: "Working",
          comment: "VoiceOver label for an agent session with a turn in flight."
        )
      )
    }
    return nil
  }

  private var kindGlyph: String {
    (record.agentWorkspace?.isEmpty == false) ? "hammer.fill" : "bubble.left"
  }

  private var subtitleWord: (text: String, color: Color)? {
    guard record.mode == .work else { return nil }
    if agentState.needsApproval {
      return (
        String(
          localized: "Waiting for you",
          comment: "Row subtitle for an agent session parked on an approval."),
        WhelkColor.accent
      )
    }
    if agentState.running {
      return (
        String(
          localized: "Working",
          comment: "Row subtitle for an agent session with a turn in flight."),
        WhelkColor.work
      )
    }
    return nil
  }

  var body: some View {
    HStack(spacing: 10) {
      RoundedRectangle(cornerRadius: 2)
        .fill(WhelkColor.background)
        .overlay(
          RoundedRectangle(cornerRadius: 2)
            .strokeBorder(WhelkColor.hairline, lineWidth: 1)
        )
        .frame(width: 30, height: 30)
        .overlay(
          Image(systemName: kindGlyph)
            .font(WhelkFont.ui(12))
            .foregroundStyle(record.mode == .work ? WhelkColor.work : WhelkColor.secondary)
        )
        .accessibilityHidden(true)

      VStack(alignment: .leading, spacing: 2) {
        Text(record.title)
          .font(WhelkFont.ui(15).weight(.medium))
          .foregroundStyle(WhelkColor.foreground)
          .lineLimit(enlargedFrom: 1)
        HStack(spacing: 5) {
          if let word = subtitleWord {
            Text(word.text)
              .font(WhelkFont.ui(11))
              .foregroundStyle(word.color)
              .lineLimit(enlargedFrom: 1)
            Text(verbatim: "·")
              .font(WhelkFont.ui(11))
              .foregroundStyle(WhelkColor.secondary)
          }
          Text(record.updatedAt, format: .relative(presentation: .named))
            .font(WhelkFont.data(11))
            .textCase(.uppercase)
            .tracking(0.66)
            .foregroundStyle(WhelkColor.secondary)
            .lineLimit(1)
            .layoutPriority(1)
        }
      }

      Spacer(minLength: 4)

      if let statusGlyph {
        Image(systemName: statusGlyph.symbol)
          .font(WhelkFont.text(.caption2))
          .foregroundStyle(statusGlyph.color)
          .accessibilityLabel(statusGlyph.label)
          .accessibilityIdentifier(
            agentState.needsApproval ? "agent-needs-you" : "agent-working"
          )
      }
      if record.pinned {
        Image(systemName: "pin.fill")
          .font(WhelkFont.text(.caption2))
          .foregroundStyle(WhelkColor.secondary)
          .accessibilityLabel("Pinned")
      }
    }
    .padding(.vertical, 2)
    .accessibilityElement(children: .combine)
  }
}

private struct SearchHitRow: View {
  let hit: RecordSearch.Hit
  @Environment(\.dynamicTypeSize) private var typeSize

  private var title: some View {
    Text(hit.conversationTitle)
      .font(WhelkFont.ui(13).weight(.medium))
      .foregroundStyle(WhelkColor.foreground)
      .lineLimit(enlargedFrom: 1)
  }

  private var metadataLayout: AnyLayout {
    WhelkFont.isEnlarged(typeSize)
      ? AnyLayout(VStackLayout(alignment: .leading, spacing: 2))
      : AnyLayout(HStackLayout(spacing: 6))
  }

  private var metadata: some View {
    metadataLayout {
      Text(speaker)
        .font(WhelkFont.data(10))
        .textCase(.uppercase)
        .tracking(0.6)
        .foregroundStyle(WhelkColor.secondary)
      if let when = hit.when {
        Text(when, format: .relative(presentation: .named))
          .font(WhelkFont.data(10))
          .textCase(.uppercase)
          .tracking(0.6)
          .foregroundStyle(WhelkColor.secondary)
      }
    }
  }

  private var speaker: String {
    switch hit.role {
    case "user":
      return String(localized: "You", comment: "The person, on a search result row.")
    case "assistant":
      return String(localized: "Assistant", comment: "The model, on a search result row.")
    default:
      return hit.role
    }
  }

  var body: some View {
    VStack(alignment: .leading, spacing: 3) {
      if WhelkFont.isEnlarged(typeSize) {
        title
        metadata
      } else {
        HStack(spacing: 6) {
          title
          Spacer(minLength: 0)
          metadata
        }
      }
      Text(hit.snippet)
        .font(WhelkFont.ui(12))
        .foregroundStyle(WhelkColor.foreground)
        .lineLimit(enlargedFrom: 2)
    }
    .accessibilityElement(children: .combine)
  }
}
