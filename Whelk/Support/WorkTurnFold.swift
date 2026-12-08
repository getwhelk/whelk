import WhelkKit

struct WorkTurnFolds {
  let folds: [MessageFold]
  private let indexByID: [MessageID: Int]

  init(_ transcript: TranscriptState) {
    folds = foldWorkTurns(
      messages: transcript.messages.map(\.shape),
      turnRunning: transcript.turnRunning,
      approvalPending: transcript.phase.awaitsApproval)
    indexByID = Dictionary(
      transcript.messages.enumerated().map { ($1.id, $0) }, uniquingKeysWith: { first, _ in first })
  }

  func fold(of message: TranscriptMessage) -> MessageFold? {
    indexByID[message.id].map { folds[$0] }
  }

  func turn(holding message: TranscriptMessage) -> WorkTurn? {
    guard let index = indexByID[message.id], folds[index].folded else { return nil }
    return folds[...index].reversed().prefix { $0.folded }.lazy.compactMap(\.turn).first
  }

  var holdsApproval: Bool {
    folds.contains { $0.turn?.phase == .awaitingApproval }
  }

  func answers(in messages: [TranscriptMessage]) -> [MessageID: String] {
    var byTurn: [Int: String] = [:]
    var byMessage: [MessageID: String] = [:]
    for message in messages {
      guard let turn = turn(holding: message) else { continue }
      let key = Int(turn.firstMessage)
      let text: String
      if let cached = byTurn[key] {
        text = cached
      } else {
        text = answer(of: turn, in: messages)
        byTurn[key] = text
      }
      byMessage[message.id] = text
    }
    return byMessage
  }

  func answer(of turn: WorkTurn, in messages: [TranscriptMessage]) -> String {
    (Int(turn.firstMessage)...Int(turn.lastMessage)).flatMap { index -> [String] in
      guard messages.indices.contains(index), folds.indices.contains(index) else { return [] }
      let segments = messages[index].segments
      return folds[index].answerSteps.compactMap { step -> String? in
        guard segments.indices.contains(Int(step)),
          case .text(let text) = segments[Int(step)]
        else { return nil }
        return text
      }
    }.joined()
  }
}

extension TranscriptMessage {
  var shape: MessageShape {
    MessageShape(
      assistant: role == .assistant,
      streaming: isStreaming,
      stopped: error != nil || stopReason == .cancelled,
      steps: segments.map { segment in
        switch segment {
        case .text: .text
        case .reasoning: .reasoning
        case .toolCall(let call):
          .tool(finished: call.status != nil, failed: call.status == .failed)
        }
      })
  }
}
