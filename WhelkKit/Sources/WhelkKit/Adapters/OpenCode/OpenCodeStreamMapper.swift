import Foundation
import WhelkCore

struct OpenCodeStreamMapper {
  enum Outcome: String {
    case completed
    case cancelled
    case failed
  }

  let sessionID: String
  var onSessionDiff: (@Sendable ([FileDiff]) -> Void)?
  private let core: OpenCodeStreamDecoder

  init(sessionID: String) {
    self.sessionID = sessionID
    core = OpenCodeStreamDecoder(sessionId: sessionID, labels: Self.labels)
  }

  var sawIdle: Bool { core.sawIdle() }
  var sawError: Bool { core.sawError() }
  var mappedEvents: Int { Int(core.mappedEvents()) }
  var errorMessageID: MessageID? { core.errorMessageId().map { MessageID($0) } }

  mutating func map(_ frame: SseFrame) -> [SessionEvent] {
    let events = SessionEvent.fromCore(core.pushFrame(data: frame.data))
    if let diff = core.takeSessionDiff() { onSessionDiff?(diff) }
    return events
  }

  mutating func finish(outcome: Outcome) -> [SessionEvent] {
    SessionEvent.fromCore(core.finish(outcome: outcome.rawValue))
  }

  private static let labels = PermissionLabels(
    titleTemplate: String(
      localized: "Allow \("{permission}")?",
      bundle: .module,
      comment: "Permission card title. The placeholder is the permission the agent asked for."
    ),
    allowOnce: String(
      localized: "Allow once",
      bundle: .module,
      comment: "Button on a permission card that approves this one action only."
    ),
    allowAlways: String(
      localized: "Always allow",
      bundle: .module,
      comment: "Button on a permission card that approves this action for the rest of the session."
    ),
    deny: String(
      localized: "Don't allow",
      bundle: .module,
      comment: "Button on a permission card that refuses the agent's action."
    )
  )
}

extension FileDiff: Identifiable {
  public var id: String { file }
}

extension SessionEvent {
  static func fromCore(_ lines: [String]) -> [SessionEvent] {
    let decoder = JSONDecoder()
    return lines.map { line in
      switch try? decoder.decode(SessionEvent.self, from: Data(line.utf8)) {
      case .error(var error):
        error.message = error.displayMessage
        return .error(error)
      case .some(let event):
        return event
      case nil:
        return .error(.undecodable(underlying: "whelk-core event failed to decode: \(line)"))
      }
    }
  }
}
