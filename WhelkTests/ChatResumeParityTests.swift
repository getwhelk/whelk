import Foundation
import Testing

@testable import Whelk
@testable import WhelkKit

@Suite("The Swift resume cursor answers the same as the core")
struct ChatResumeParityTests {
  private enum Step {
    case received(UInt64)
    case dropped(clean: Bool)
  }

  private func core(_ decision: ResumeDecision) -> ChatResumeCursor.Decision {
    switch decision {
    case .reconnect(let path, let attempt, let afterMillis):
      .reconnect(path: path, attempt: Int(attempt), afterMillis: afterMillis)
    case .giveUp:
      .giveUp
    }
  }

  @Test("every step of a drop, a resume and a give-up decides the same way")
  func sameDecisions() {
    let steps: [Step] =
      [.received(120), .dropped(clean: false), .received(30), .dropped(clean: true)]
      + [.dropped(clean: true)] + [.dropped(clean: false)]
      + Array(repeating: .dropped(clean: false), count: 9)
    let rust = ChatResume(turn: "t-1")
    var swift = ChatResumeCursor(turn: "t-1")
    for step in steps {
      switch step {
      case .received(let bytes):
        rust.received(bytes: bytes)
        swift.received(bytes)
        #expect(rust.cursor() == swift.cursor)
      case .dropped(let clean):
        #expect(core(rust.dropped(endedCleanly: clean)) == swift.dropped(endedCleanly: clean))
      }
    }
  }

  @Test("the header names, the turn rule and the queue bound match the core")
  func sameConstants() {
    #expect(chatTurnHeader() == ChatResumeCursor.turnHeader)
    #expect(chatResumableHeader() == ChatResumeCursor.resumableHeader)
    for turn in [
      "a-1", "3F2504E0-4F89", "", "..", "a/b", "a?b", String(repeating: "a", count: 129),
    ] {
      #expect(chatTurnIsResumable(turn: turn) == ChatResumeCursor.isValidTurn(turn), "\(turn)")
    }
    let queued = (0...).lazy.map { queuedSendWaitMillis(attempt: UInt32($0)) }
      .prefix { $0 != nil }.compactMap { $0 }.reduce(0, +)
    #expect(queued <= UInt64(ChatResumeCursor.queuedFor.components.seconds) * 1_000)
    #expect(queued > UInt64(ChatResumeCursor.queuedFor.components.seconds - 15) * 1_000)
  }
}
