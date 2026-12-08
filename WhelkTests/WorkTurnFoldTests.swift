import Foundation
import Testing

@testable import Whelk
@testable import WhelkKit

@Suite("Work turn fold parity")
struct WorkTurnFoldTests {
  private func tool(_ status: ToolCallStatus?) -> TranscriptMessage.Segment {
    .toolCall(.init(id: ToolCallID(rawValue: "t"), name: "bash", status: status))
  }

  @Test func theCoreFoldsTheTurnThisClientShapes() throws {
    var state = TranscriptState()
    state.messages = [
      TranscriptMessage(id: MessageID(rawValue: "u1"), role: .user, segments: [.text("Fix it.")]),
      TranscriptMessage(
        id: MessageID(rawValue: "a1"), role: .assistant,
        segments: [.text("Looking."), tool(.completed)], stopReason: .toolUse),
      TranscriptMessage(
        id: MessageID(rawValue: "a2"), role: .assistant,
        segments: [tool(.failed), .text("Fixed.")], stopReason: .natural),
    ]
    let folds = WorkTurnFolds(state)
    let turn = try #require(folds.fold(of: state.messages[1])?.turn)
    #expect(turn.phase == .done)
    #expect(turn.tools == 2 && turn.failed == 1)
    #expect(folds.fold(of: state.messages[0])?.turn == nil)
    #expect(folds.fold(of: state.messages[2])?.answerSteps == [1])
    #expect(folds.turn(holding: state.messages[2]) == turn)
    #expect(folds.answer(of: turn, in: state.messages) == "Fixed.")
  }
}
