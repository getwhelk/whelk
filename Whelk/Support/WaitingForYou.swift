import Foundation
import Observation
import WhelkKit

struct WaitingEntry: Identifiable, Equatable, Sendable {
  let conversationID: ConversationID
  let sessionTitle: String
  let request: PermissionRequest
  let label: WaitLabel
  let askedAt: Date?

  var id: String { "\(conversationID.rawValue)/\(request.requestID.rawValue)" }
}

extension WaitLabel {
  var title: String {
    switch self {
    case .send:
      String(localized: "Send", comment: "Waiting for you label: the action sends a message.")
    case .post:
      String(localized: "Post", comment: "Waiting for you label: the action posts a comment.")
    case .push:
      String(localized: "Push", comment: "Waiting for you label: the action pushes a branch.")
    case .openPr:
      String(
        localized: "Open a PR", comment: "Waiting for you label: the action opens a pull request.")
    case .merge:
      String(
        localized: "Merge", comment: "Waiting for you label: the action merges a pull request.")
    case .fetch:
      String(localized: "Fetch", comment: "Waiting for you label: the action reads a web page.")
    case .answer:
      String(localized: "Answer", comment: "Waiting for you label: the agent asks a question.")
    case .approve:
      String(localized: "Approve", comment: "Waiting for you label: any other approval.")
    }
  }
}

@MainActor
@Observable
final class WaitingForYou {
  private(set) var entries: [WaitingEntry] = []
  private(set) var unreadable = 0

  struct Folded: Sendable {
    var entries: [WaitingEntry]
    var unreadable: Int
  }

  nonisolated static func fold(_ store: ConversationStore) -> Folded {
    let asking = (try? store.conversationsAskingPermission()) ?? []
    let sessions = asking.map { record in
      WaitingSession(
        conversationId: record.id.rawValue,
        title: record.title,
        events: (try? RustProjector.timedForCore(try store.liveTail(for: record.id)))
          ?? [TimedEvent(timestampMs: nil, eventJson: "")]
      )
    }
    let list = waitingForYou(sessions: sessions)
    let decoder = JSONDecoder()
    let entries = list.items.compactMap { item -> WaitingEntry? in
      guard
        let request = try? decoder.decode(
          PermissionRequest.self, from: Data(item.requestJson.utf8))
      else { return nil }
      return WaitingEntry(
        conversationID: ConversationID(item.conversationId),
        sessionTitle: item.sessionTitle,
        request: request,
        label: item.label,
        askedAt: item.askedAtMs.map { Date(timeIntervalSince1970: Double($0) / 1000) }
      )
    }
    return Folded(entries: entries, unreadable: list.unreadable.count)
  }

  func apply(_ folded: Folded) {
    if entries != folded.entries { entries = folded.entries }
    if unreadable != folded.unreadable { unreadable = folded.unreadable }
  }

  func follow(_ store: ConversationStore) async {
    do {
      for try await _ in store.observeLastEventRow() {
        apply(await Task.detached(priority: .utility) { Self.fold(store) }.value)
        try await Task.sleep(for: .milliseconds(300))
      }
    } catch {
    }
  }
}
