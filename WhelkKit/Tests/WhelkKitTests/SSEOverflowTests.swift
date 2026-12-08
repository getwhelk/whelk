import Foundation
import Testing

@testable import WhelkKit

@Suite("The SSE frame overrun through the core table")
struct SSEOverflowTests {
  @Test("the overrun event says what happened and what to check")
  func overflowEventIsActionable() {
    let error = AdapterError.frameTooLarge.sessionError(messageID: nil)
    #expect(error.code == .decode)
    #expect(error.message.contains("8 MB"))
    #expect(error.underlying?.contains("8388608") == true)
  }

  @Test("the overrun sentence matches the shared fixture, word for word")
  func overflowSentenceMatchesTheSharedFixture() throws {
    let url = try #require(
      Bundle.module.url(
        forResource: "overflow-message", withExtension: "txt", subdirectory: "Fixtures/wire"
      ))
    let expected = try String(contentsOf: url, encoding: .utf8)
      .trimmingCharacters(in: .whitespacesAndNewlines)
    #expect(AdapterError.frameTooLarge.sessionError(messageID: nil).message == expected)
  }
}
