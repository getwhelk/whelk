import Foundation
import Testing

@testable import Whelk
@testable import WhelkKit

@Suite("First answer parity")
struct FirstAnswerTests {
  private struct Case: Decodable {
    struct Answer: Decodable {
      var message_id: String
      var role: String
      var stop_reason: String?
      var failed: Bool
      var text: String
    }
    var name: String
    var recorded: String?
    var cloud: Bool
    var answer: Answer?
    var expect: String?
  }

  private static func cases() throws -> [Case] {
    let url = URL(fileURLWithPath: #filePath)
      .deletingLastPathComponent().deletingLastPathComponent()
      .appendingPathComponent("whelk-core/tests/fixtures/first_answer.json")
    return try JSONDecoder().decode([Case].self, from: Data(contentsOf: url))
  }

  private func message(_ answer: Case.Answer) -> TranscriptMessage {
    TranscriptMessage(
      id: MessageID(rawValue: answer.message_id),
      role: Role(rawValue: answer.role) ?? .unknown,
      segments: [.text(answer.text)],
      stopReason: answer.stop_reason.flatMap(StopReason.init(rawValue:)),
      error: answer.failed ? SessionError(code: .unknown, message: "x") : nil)
  }

  @Test func everySharedCaseGetsTheSameAnswerAsTheCore() throws {
    let cases = try Self.cases()
    #expect(!cases.isEmpty)
    for test in cases {
      let found = FirstAnswer.recorded(
        stored: test.recorded ?? "", finished: test.answer.map(message), cloud: test.cloud)
      #expect(found == test.expect, "\(test.name)")
    }
  }
}
