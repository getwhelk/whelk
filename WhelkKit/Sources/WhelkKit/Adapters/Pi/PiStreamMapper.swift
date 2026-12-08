import Foundation
import WhelkCore

struct PiStreamMapper {
  enum Outcome: String {
    case completed
    case cancelled
    case failed
  }

  var onFileChange: (@Sendable (FileDiff) -> Void)?
  private let core: PiStreamDecoder

  init(firstMessageID: String? = nil) {
    core = PiStreamDecoder(firstMessageId: firstMessageID, labels: Self.labels)
  }

  var sawSettled: Bool { core.sawSettled() }
  var sawError: Bool { core.sawError() }
  var mappedEvents: Int { Int(core.mappedEvents()) }
  var errorMessageID: MessageID? { core.errorMessageId().map { MessageID($0) } }

  mutating func map(_ line: String) -> [SessionEvent] {
    let events = SessionEvent.fromCore(core.pushLine(line: line))
    for diff in core.takeFileChanges() { onFileChange?(diff) }
    return events
  }

  mutating func finish(outcome: Outcome) -> [SessionEvent] {
    SessionEvent.fromCore(core.finish(outcome: outcome.rawValue))
  }

  private static let labels = PiLabels(
    allow: String(
      localized: "Allow",
      bundle: .module,
      comment: "Button on a permission card that approves the agent's action."
    ),
    deny: String(
      localized: "Don't allow",
      bundle: .module,
      comment: "Button on a permission card that refuses the agent's action."
    ),
    untitled: String(
      localized: "The agent needs a decision",
      bundle: .module,
      comment: "Permission card title when the agent supplied none of its own."
    )
  )
}

public enum PiFileDiff {
  static func make(toolName: String, args: JSONValue?) -> FileDiff? {
    piFileDiff(toolName: toolName, argsJson: args?.compactJSON)
  }

  public static func merge(_ existing: FileDiff, _ new: FileDiff) -> FileDiff {
    piFileDiffMerge(existing: existing, new: new)
  }
}
