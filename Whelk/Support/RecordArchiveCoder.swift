import Foundation
import WhelkKit

struct RecordArchiveImport: Equatable {
  var conversations = 0
  var projects = 0
  var servers = 0
  var serversNeedingKeys = 0
  var eventsDropped = 0
}

enum RecordArchiveCoder {
  static func export(conversations: ConversationStore, passphrase: String) async throws -> Data {
    try await Task.detached(priority: .userInitiated) {
      try conversations.exportArchive(passphrase: passphrase)
    }.value
  }

  @discardableResult
  static func restore(
    _ sealed: Data, passphrase: String, conversations: ConversationStore
  ) async throws -> RecordArchiveImport {
    let summary = try await Task.detached(priority: .userInitiated) {
      try conversations.importArchive(sealed, passphrase: passphrase)
    }.value
    return RecordArchiveImport(
      conversations: Int(summary.conversations),
      projects: Int(summary.projects),
      servers: Int(summary.servers),
      serversNeedingKeys: Int(summary.serversNeedingKeys),
      eventsDropped: Int(summary.eventsDropped))
  }
}
