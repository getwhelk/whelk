import Foundation
import WhelkKit

enum RecordSearch {
  struct Hit: Identifiable, Equatable {
    let conversationID: ConversationID
    let conversationTitle: String
    let when: Date?
    let role: String
    let snippet: String

    var id: String { "\(conversationID.rawValue)#\(index)" }
    let index: Int
  }

  struct Results: Equatable {
    var hits: [Hit] = []
    var truncated: Bool = false
  }

  static var minimumQueryCharacters: Int { Int(searchMinQueryChars()) }

  static var conversationCeiling: Int { Int(searchMaxConversations()) }

  static func search(
    query: String,
    in store: ConversationStore
  ) throws -> Results {
    guard query.trimmingCharacters(in: .whitespacesAndNewlines).count >= minimumQueryCharacters
    else {
      return Results()
    }
    let all = try store.conversations()
    let ceiling = Int(searchMaxConversations())
    var results = Results(hits: [], truncated: all.count > ceiling)
    for conversation in all.prefix(ceiling) {
      try Task.checkCancellation()
      let records = try store.events(for: conversation.id)
      guard let folded = try? RustProjector.timedForCore(records) else { continue }
      let json = foldEventLog(events: folded)
      guard !json.isEmpty else { continue }
      for hit in searchTranscript(foldedJson: json, query: query) {
        results.hits.append(
          Hit(
            conversationID: conversation.id,
            conversationTitle: conversation.title,
            when: hit.whenMs.map { Date(timeIntervalSince1970: Double($0) / 1000) },
            role: hit.role,
            snippet: hit.snippet,
            index: results.hits.count
          ))
      }
    }
    return results
  }
}
