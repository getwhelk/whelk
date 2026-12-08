import Foundation
import WhelkCore
import WhelkKit

extension AppEnvironment {
  // Whether a person turned on the Spotlight index. Off by default.
  var spotlightIndexingEnabled: Bool {
    UserDefaults.standard.bool(forKey: SettingsKeys.spotlightIndexing)
  }

  // Wire the entity source to the stores, follow changes, and index once. The
  // app calls this at launch. Each later change reindexes only when the setting
  // is on; turning the setting off clears the index.
  func startSpotlight() {
    WhelkSpotlightSource.shared.chats = { [weak self] in self?.chatEntities() ?? [] }
    WhelkSpotlightSource.shared.workSessions = { [weak self] in self?.workSessionEntities() ?? [] }
    WhelkSpotlightSource.shared.agents = { [weak self] in self?.agentEntities() ?? [] }
    WhelkSpotlightSource.shared.cards = { [weak self] in self?.cardEntities() ?? [] }

    refreshSpotlight()

    NotificationCenter.default.addObserver(
      forName: PresetStore.didChange, object: nil, queue: nil
    ) { [weak self] _ in
      Task { @MainActor in self?.refreshSpotlight() }
    }

    spotlightConversationWatcher?.cancel()
    spotlightConversationWatcher = Task { [weak self] in
      guard let stream = self?.conversations.observeConversations() else { return }
      do {
        for try await _ in stream {
          if Task.isCancelled { return }
          self?.refreshSpotlight()
        }
      } catch {
        return
      }
    }
  }

  // Index the current chats, Work sessions and agents, or clear the index when
  // the setting is off.
  func refreshSpotlight() {
    guard spotlightIndexingEnabled else {
      Task { await WhelkSpotlightIndexer.clear() }
      return
    }
    let chats = chatEntities()
    let workSessions = workSessionEntities()
    let agents = agentEntities()
    let cards = cardEntities()
    Task {
      await WhelkSpotlightIndexer.replaceAll(
        chats: chats, workSessions: workSessions, agents: agents, cards: cards)
    }
  }

  private func conversationRecords() -> [ConversationRecord] {
    (try? conversations.conversations()) ?? []
  }

  private func chatEntities() -> [WhelkChatEntity] {
    conversationRecords()
      .filter { $0.mode == .chat }
      .map { WhelkChatEntity(id: $0.id.rawValue, title: chatTitle($0), summary: "") }
  }

  private func workSessionEntities() -> [WhelkWorkSessionEntity] {
    conversationRecords()
      .filter { $0.mode == .work }
      .map {
        WhelkWorkSessionEntity(
          id: $0.id.rawValue, title: workTitle($0), summary: workSummary($0))
      }
  }

  private func agentEntities() -> [WhelkAgentEntity] {
    let presetList = (try? presets.presets()) ?? []
    return presetList.map {
      WhelkAgentEntity(id: $0.id.rawValue, title: agentTitle($0), summary: agentSummary($0))
    }
  }

  // The board cards an agent pinned, across every project. The id joins the
  // conversation and the card, so two projects never collide.
  private func cardEntities() -> [WhelkCardEntity] {
    var seen = Set<String>()
    var result: [WhelkCardEntity] = []
    for project in (try? projects.projects()) ?? [] {
      for card in Board.cards(in: project.id, store: conversations) {
        let id = "\(card.conversationId)/\(card.cardId)"
        guard seen.insert(id).inserted else { continue }
        let title =
          whelkTrimmedTitle(card.title)
          ?? String(
            localized: "Untitled card",
            comment: "The Spotlight title for a board card with no title.")
        result.append(
          WhelkCardEntity(
            id: id, conversationId: card.conversationId, title: title,
            summary: whelkCardSummary(line: card.line, state: card.state)))
      }
    }
    return result
  }

  private func chatTitle(_ record: ConversationRecord) -> String {
    whelkTrimmedTitle(record.title)
      ?? String(localized: "Untitled chat", comment: "The Spotlight title for a chat with no name.")
  }

  private func workTitle(_ record: ConversationRecord) -> String {
    whelkTrimmedTitle(record.title)
      ?? String(
        localized: "Untitled Work session",
        comment: "The Spotlight title for a Work session with no name.")
  }

  // A Work session's summary is where it runs, never its transcript.
  private func workSummary(_ record: ConversationRecord) -> String {
    whelkWorkspaceSummary(workspace: record.agentWorkspace)
  }

  private func agentTitle(_ preset: PresetRecord) -> String {
    whelkTrimmedTitle(preset.name)
      ?? String(
        localized: "Untitled agent", comment: "The Spotlight title for a saved agent with no name.")
  }

  // A saved agent's summary is the first line of its instructions, cut short.
  private func agentSummary(_ preset: PresetRecord) -> String {
    whelkAgentSummary(systemPrompt: preset.systemPrompt)
  }
}
