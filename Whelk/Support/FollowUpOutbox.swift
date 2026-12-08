import Foundation
import WhelkCore
import WhelkKit

extension AppEnvironment {
  func resolveMentions(in text: String) -> [ContextSnapshot] {
    let mentions = parseMentions(text: text)
    guard !mentions.isEmpty else { return [] }
    let held = (try? mentionGrants.grants()) ?? []
    let names = held.map(\.name)

    var found: [ContextSnapshot] = []
    for mention in mentions where !mention.target.isEmpty {
      guard let named = mentionGrantNamed(mention: mention.target, grantNames: names),
        let grant = held.first(where: { $0.name == named }),
        let root = folderURL(for: grant)
      else { continue }
      let under = mentionUnderGrant(mention: mention.target, grantName: named)
      let opened = root.startAccessingSecurityScopedResource()
      defer { if opened { root.stopAccessingSecurityScopedResource() } }
      let json = mentionResolveLocal(root: root.path, messageId: "", mention: under)
      guard !json.isEmpty, let data = json.data(using: .utf8),
        var snapshot = try? JSONDecoder().decode(ContextSnapshot.self, from: data)
      else { continue }
      snapshot.mention = mention.target
      found.append(snapshot)
    }
    return found
  }

  nonisolated static func encodedSnapshots(_ snapshots: [ContextSnapshot]) -> String {
    guard !snapshots.isEmpty, let data = try? JSONEncoder().encode(snapshots) else { return "[]" }
    return String(data: data, encoding: .utf8) ?? "[]"
  }

  func mentionedFollowUp(_ id: QueueID, text: String, in conversationID: ConversationID) -> String {
    let snapshots = resolveMentions(in: text)
    let stamped = snapshots.map { snapshot -> SessionEvent in
      var snapshot = snapshot
      snapshot.messageID = MessageID(id.rawValue)
      return .contextSnapshot(snapshot)
    }
    _ = try? conversations.appendBatch(stamped, to: conversationID)
    return mentionPrompt(prompt: text, snapshotsJson: Self.encodedSnapshots(snapshots))
  }

  @discardableResult
  func queueFollowUp(_ text: String, in conversationID: ConversationID) throws -> QueueID {
    let id = QueueID.generate()
    _ = try conversations.append(
      .promptQueued(PromptQueued(queueID: id, text: text, reason: .followUp)), to: conversationID)
    return id
  }

  func nextFollowUp(
    of state: TranscriptState, armed: Bool, turnIdle: Bool, conversation id: ConversationID
  ) -> QueueID? {
    return WhelkCore.nextFollowUp(
      entries: Self.entries(state), armed: armed, turnIdle: turnIdle,
      sending: followUpSends.contains(id)
    ).map { QueueID($0) }
  }

  func drainAllFollowUps() async {
    for conversationID in (try? conversations.conversationsWithQueuedPrompts()) ?? [] {
      await drainChatFollowUps(in: conversationID)
      await drainArmedFollowUps(in: conversationID)
    }
  }

  func drainChatFollowUps(in conversationID: ConversationID) async {
    guard let record = ((try? conversations.conversation(id: conversationID)) ?? nil),
      record.mode == .chat, activeTurnModels[conversationID] == nil,
      let context = chatContext(for: record),
      followUpSends.insert(conversationID).inserted
    else { return }
    guard let state = try? await currentTranscript(for: conversationID),
      let next = WhelkCore.nextFollowUp(
        entries: Self.entries(state), armed: false,
        turnIdle: state.phase.isIdle, sending: false
      ).map({ QueueID($0) }),
      let text = state.queuedPrompts.first(where: { $0.id == next })?.text
    else {
      followUpSends.remove(conversationID)
      return
    }
    let mentioned = mentionedFollowUp(next, text: text, in: conversationID)
    guard (try? deliverFollowUp(next, in: conversationID)) != nil,
      let delivered = try? await currentTranscript(for: conversationID)
    else {
      followUpSends.remove(conversationID)
      return
    }
    let store = attachments
    let history = await Task.detached(priority: .userInitiated) {
      let carried = (try? store.attachmentsWithBytes(in: conversationID)) ?? [:]
      let earlier = delivered.messages.dropLast().map { message in
        let files = carried[message.id] ?? []
        return ChatMessage(
          role: message.role, content: promptText(message.text, inlining: files), attachments: files
        )
      }
      let files = carried[MessageID(next.rawValue)] ?? []
      return earlier + [
        ChatMessage(
          role: .user, content: promptText(mentioned, inlining: files), attachments: files)
      ]
    }.value
    let request = ChatRequest(
      model: context.model, messages: history, systemPrompt: systemPrompt(for: conversationID))
    Task { [weak self] in
      try? await self?.runTurn(
        request, in: conversationID, server: context.server, options: .init())
      self?.followUpSends.remove(conversationID)
      await self?.drainChatFollowUps(in: conversationID)
    }
  }

  private func chatContext(for record: ConversationRecord) -> (server: ServerConfig, model: String)?
  {
    conversationRoute(server: record.serverId, model: record.modelId)
  }

  private static func entries(_ state: TranscriptState) -> [OutboxEntry] {
    state.queuedPrompts.map { prompt in
      OutboxEntry(
        id: prompt.id.rawValue, followUp: prompt.isFollowUp, state: coreState(prompt.state))
    }
  }

  func deliverFollowUp(_ id: QueueID, in conversationID: ConversationID) throws {
    let sent = SessionEvent.promptDequeued(PromptDequeued(queueID: id, outcome: .sent))
    let store = conversations
    let batch = Self.withFollowUps([sent]) { try store.queueEvents(for: conversationID) }
    try conversations.appendBatch(batch, to: conversationID)
  }

  func drainArmedFollowUps(in conversationID: ConversationID) async {
    guard let state = try? await currentTranscript(for: conversationID),
      let id = nextFollowUp(
        of: state, armed: true, turnIdle: false, conversation: conversationID),
      let adapter = followUpAdapter(for: conversationID)
    else { return }
    await post(id, in: conversationID, through: adapter)
  }

  func retryFollowUp(_ id: QueueID, in conversationID: ConversationID) async {
    guard let adapter = followUpAdapter(for: conversationID) else { return }
    await post(id, in: conversationID, through: adapter)
  }

  private func post(
    _ id: QueueID, in conversationID: ConversationID, through adapter: WhelkHubAdapter
  )
    async
  {
    let files = (try? attachments.attachmentsWithBytes(in: conversationID))?[MessageID(id.rawValue)]
    await sendFollowUp(id, in: conversationID) { text in
      let mentioned = mentionedFollowUp(id, text: text, in: conversationID)
      let prompt = workTurnPrompt(mentioned, attaching: files ?? [])
      if try await adapter.sendFollowUp(prompt.text, queueID: id, images: prompt.images) {
        noteImagesWithheld(in: conversationID)
      }
    }
  }

  func sendFollowUp(
    _ id: QueueID, in conversationID: ConversationID,
    post: (String) async throws -> Void
  ) async {
    guard followUpSends.insert(conversationID).inserted else { return }
    guard
      let text = (try? await currentTranscript(for: conversationID))?.queuedPrompts
        .first(where: { $0.id == id })?.text
    else {
      followUpSends.remove(conversationID)
      return
    }
    let outcome: QueueOutcome
    do {
      try await post(text)
      outcome = .delivered
    } catch {
      outcome = .failed
    }
    _ = try? conversations.append(
      .promptDequeued(PromptDequeued(queueID: id, outcome: outcome)), to: conversationID)
    followUpSends.remove(conversationID)
    if outcome == .delivered { await drainArmedFollowUps(in: conversationID) }
  }

  nonisolated static func withFollowUps(
    _ incoming: [SessionEvent], recorded: () throws -> [SessionEvent]
  ) -> [SessionEvent] {
    let starts = incoming.contains {
      if case .promptDequeued(let dequeued) = $0 { dequeued.outcome == .sent } else { false }
    }
    guard starts,
      let recordedLines = try? RustProjector.encodeForCore(recorded()),
      let incomingLines = try? RustProjector.encodeForCore(incoming)
    else { return incoming }
    let decoder = JSONDecoder()
    let lines = deliverFollowUps(recorded: recordedLines, incoming: incomingLines)
    let events = lines.compactMap { try? decoder.decode(SessionEvent.self, from: Data($0.utf8)) }
    return events.count == lines.count ? events : incoming
  }

  private func followUpAdapter(for conversationID: ConversationID) -> WhelkHubAdapter? {
    guard let record = ((try? conversations.conversation(id: conversationID)) ?? nil),
      record.agentHarness == .whelkHub || record.agentHarness == .acpDsh,
      let sessionID = record.agentSessionId,
      let baseURL = agentBaseURL(for: conversationID)
    else { return nil }
    return WhelkHubAdapter(
      baseURL: baseURL, sessionID: sessionID, token: hubBearer(forHost: baseURL),
      member: agentToken(forHost: baseURL))
  }

  private static func coreState(_ state: QueuedPrompt.State) -> OutboxState {
    switch state {
    case .queued: .queued
    case .delivered: .delivered
    case .failed: .failed
    }
  }
}
