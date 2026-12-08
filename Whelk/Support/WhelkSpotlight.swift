import AppIntents
import CoreSpotlight
import Foundation
import UniformTypeIdentifiers
import WhelkKit
import os

private let spotlightLog = Logger(subsystem: "app.whelk.Whelk", category: "spotlight")

// WHK-1882. Whelk puts a title and a short summary of each chat, Work session
// and saved agent into the App Intents semantic index, so Siri AI and Spotlight
// can find them. The feature is off until a person turns it on, and the setting
// says that Siri can use the indexed text and can process it on Apple's servers.
// The index never holds a transcript. Turning the setting off removes every
// item.

// The three things Whelk indexes, as App Intents entities. The id is the
// record's stable identifier, so an item never duplicates across a reindex.

struct WhelkChatEntity: AppEntity, IndexedEntity {
  static let typeDisplayRepresentation = TypeDisplayRepresentation(
    name: LocalizedStringResource("Chat", comment: "The Spotlight item type for a Whelk chat."))
  static let defaultQuery = WhelkChatEntityQuery()

  let id: String
  let title: String
  let summary: String

  var displayRepresentation: DisplayRepresentation {
    DisplayRepresentation(title: "\(title)", subtitle: summary.isEmpty ? nil : "\(summary)")
  }

  var attributeSet: CSSearchableItemAttributeSet {
    whelkAttributeSet(title: title, summary: summary)
  }
}

struct WhelkWorkSessionEntity: AppEntity, IndexedEntity {
  static let typeDisplayRepresentation = TypeDisplayRepresentation(
    name: LocalizedStringResource(
      "Work Session", comment: "The Spotlight item type for a Whelk Work session."))
  static let defaultQuery = WhelkWorkSessionEntityQuery()

  let id: String
  let title: String
  let summary: String

  var displayRepresentation: DisplayRepresentation {
    DisplayRepresentation(title: "\(title)", subtitle: summary.isEmpty ? nil : "\(summary)")
  }

  var attributeSet: CSSearchableItemAttributeSet {
    whelkAttributeSet(title: title, summary: summary)
  }
}

struct WhelkAgentEntity: AppEntity, IndexedEntity {
  static let typeDisplayRepresentation = TypeDisplayRepresentation(
    name: LocalizedStringResource(
      "Agent", comment: "The Spotlight item type for a saved Whelk agent."))
  static let defaultQuery = WhelkAgentEntityQuery()

  let id: String
  let title: String
  let summary: String

  var displayRepresentation: DisplayRepresentation {
    DisplayRepresentation(title: "\(title)", subtitle: summary.isEmpty ? nil : "\(summary)")
  }

  var attributeSet: CSSearchableItemAttributeSet {
    whelkAttributeSet(title: title, summary: summary)
  }
}

// A board card is Whelk's ticket: an agent pins it to a project. A person can
// pick one by voice to open its Work session (WHK-1888).
struct WhelkCardEntity: AppEntity, IndexedEntity {
  static let typeDisplayRepresentation = TypeDisplayRepresentation(
    name: LocalizedStringResource("Card", comment: "The Spotlight item type for a board card."))
  static let defaultQuery = WhelkCardEntityQuery()

  let id: String
  let conversationId: String
  let title: String
  let summary: String

  var displayRepresentation: DisplayRepresentation {
    DisplayRepresentation(title: "\(title)", subtitle: summary.isEmpty ? nil : "\(summary)")
  }

  var attributeSet: CSSearchableItemAttributeSet {
    whelkAttributeSet(title: title, summary: summary)
  }
}

// A record's title with surrounding whitespace removed, or nil when nothing is
// left. The caller supplies the localized fallback for a nameless item.
func whelkTrimmedTitle(_ raw: String) -> String? {
  let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
  return trimmed.isEmpty ? nil : trimmed
}

// A saved agent's summary is the first line of its instructions, trimmed and
// cut to 160 characters. It never carries a transcript.
func whelkAgentSummary(systemPrompt: String) -> String {
  let firstLine =
    systemPrompt
    .split(whereSeparator: \.isNewline)
    .first
    .map(String.init)?
    .trimmingCharacters(in: .whitespaces) ?? ""
  return String(firstLine.prefix(160))
}

// A Work session's summary is the last path component of its workspace, so a
// person can tell two sessions apart. It never carries a transcript.
func whelkWorkspaceSummary(workspace: String?) -> String {
  guard let workspace, !workspace.isEmpty else { return "" }
  let name = (workspace as NSString).lastPathComponent
  return name.isEmpty ? workspace : name
}

// A board card's summary is its status line, cut to 160 characters, or its
// state when the line is empty. It never carries a transcript.
func whelkCardSummary(line: String, state: String) -> String {
  let trimmed = line.trimmingCharacters(in: .whitespacesAndNewlines)
  if !trimmed.isEmpty { return String(trimmed.prefix(160)) }
  return state.trimmingCharacters(in: .whitespacesAndNewlines)
}

private func whelkAttributeSet(title: String, summary: String) -> CSSearchableItemAttributeSet {
  let attributes = CSSearchableItemAttributeSet(contentType: .text)
  attributes.title = title
  if !summary.isEmpty {
    attributes.contentDescription = summary
  }
  return attributes
}

// A tapped result opens the item through the app's own `whelk://` router, so
// this feature adds no new navigation path. An agent has no deep link yet, so
// it opens Settings.

extension WhelkChatEntity: URLRepresentableEntity {
  static var urlRepresentation: URLRepresentation {
    "whelk://conversation/\(.id)"
  }
}

extension WhelkWorkSessionEntity: URLRepresentableEntity {
  static var urlRepresentation: URLRepresentation {
    "whelk://conversation/\(.id)"
  }
}

// An agent has no deep link of its own, so a tapped result opens Settings,
// where the saved agents live.
extension WhelkAgentEntity: URLRepresentableEntity {
  static var urlRepresentation: URLRepresentation {
    "whelk://settings"
  }
}

// A card carries its conversationId, so the Work intents (WHK-1884) open the
// Work session it belongs to. The card id stays unique per card, so it is not
// the conversation id, and the URL DSL interpolates only the id; the open goes
// through the intent, not a URL.

// The entity queries read the current snapshot that the app publishes. The
// source stays empty until the app sets it, so a query before launch returns
// nothing rather than reaching for a store that is not ready.

struct WhelkChatEntityQuery: EntityQuery {
  func entities(for identifiers: [String]) async -> [WhelkChatEntity] {
    let ids = Set(identifiers)
    return await WhelkSpotlightSource.shared.chats().filter { ids.contains($0.id) }
  }

  func suggestedEntities() async -> [WhelkChatEntity] {
    await WhelkSpotlightSource.shared.chats()
  }
}

struct WhelkWorkSessionEntityQuery: EntityQuery {
  func entities(for identifiers: [String]) async -> [WhelkWorkSessionEntity] {
    let ids = Set(identifiers)
    return await WhelkSpotlightSource.shared.workSessions().filter { ids.contains($0.id) }
  }

  func suggestedEntities() async -> [WhelkWorkSessionEntity] {
    await WhelkSpotlightSource.shared.workSessions()
  }
}

struct WhelkAgentEntityQuery: EntityQuery {
  func entities(for identifiers: [String]) async -> [WhelkAgentEntity] {
    let ids = Set(identifiers)
    return await WhelkSpotlightSource.shared.agents().filter { ids.contains($0.id) }
  }

  func suggestedEntities() async -> [WhelkAgentEntity] {
    await WhelkSpotlightSource.shared.agents()
  }
}

struct WhelkCardEntityQuery: EntityQuery {
  func entities(for identifiers: [String]) async -> [WhelkCardEntity] {
    let ids = Set(identifiers)
    return await WhelkSpotlightSource.shared.cards().filter { ids.contains($0.id) }
  }

  func suggestedEntities() async -> [WhelkCardEntity] {
    await WhelkSpotlightSource.shared.cards()
  }
}

// The app sets these closures from its stores. The query and the index read
// them on the main actor, so store access stays on the main actor.

@MainActor
final class WhelkSpotlightSource {
  static let shared = WhelkSpotlightSource()

  var chats: @MainActor () -> [WhelkChatEntity] = { [] }
  var workSessions: @MainActor () -> [WhelkWorkSessionEntity] = { [] }
  var agents: @MainActor () -> [WhelkAgentEntity] = { [] }
  var cards: @MainActor () -> [WhelkCardEntity] = { [] }

  private init() {}
}

// The indexer replaces the whole index on each change. The set is small (a
// title and a short summary each), so a full replace stays cheap and never
// leaves a deleted item behind.

enum WhelkSpotlightIndexer {
  static func replaceAll(
    chats: [WhelkChatEntity], workSessions: [WhelkWorkSessionEntity],
    agents: [WhelkAgentEntity], cards: [WhelkCardEntity]
  ) async {
    let index = CSSearchableIndex.default()
    // Indexing is best-effort background work: a failure must never interrupt a
    // person, so it is logged, not raised.
    do {
      try await index.deleteAllSearchableItems()
      try await index.indexAppEntities(chats)
      try await index.indexAppEntities(workSessions)
      try await index.indexAppEntities(agents)
      try await index.indexAppEntities(cards)
    } catch {
      // lint-copy: not-user-facing
      spotlightLog.error("reindex failed: \(error.localizedDescription, privacy: .public)")
    }
  }

  static func clear() async {
    do {
      try await CSSearchableIndex.default().deleteAllSearchableItems()
    } catch {
      // lint-copy: not-user-facing
      spotlightLog.error("clear failed: \(error.localizedDescription, privacy: .public)")
    }
  }
}
