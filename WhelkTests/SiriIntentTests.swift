import Foundation
import Testing
import WhelkKit

@testable import Whelk

@Suite("Siri Work status reports counts, never content")
struct SiriIntentTests {
  @Test("No Work sessions")
  func none() {
    #expect(
      whelkWorkStatusLine(WhelkWorkStatus(total: 0, waiting: 0))
        == "No Work sessions are running.")
  }

  @Test("Running, none waiting")
  func runningNoneWaiting() {
    #expect(
      whelkWorkStatusLine(WhelkWorkStatus(total: 2, waiting: 0))
        == "Work sessions running: 2. None wait for you.")
  }

  @Test("Running and waiting")
  func runningAndWaiting() {
    #expect(
      whelkWorkStatusLine(WhelkWorkStatus(total: 3, waiting: 1))
        == "Work sessions running: 3. Waiting for you: 1.")
  }

  @Test("The Siri answer is the newest assistant text, without reasoning")
  func latestAssistantText() {
    var transcript = TranscriptState()
    transcript.messages = [
      TranscriptMessage(id: MessageID("u"), role: .user, segments: [.text("hi")]),
      TranscriptMessage(
        id: MessageID("a"), role: .assistant,
        segments: [.reasoning("thinking"), .text("  The answer.  ")]),
    ]
    #expect(whelkLatestAssistantText(transcript) == "The answer.")
  }

  @Test("No assistant message gives no Siri answer")
  func noAssistantText() {
    var transcript = TranscriptState()
    transcript.messages = [
      TranscriptMessage(id: MessageID("u"), role: .user, segments: [.text("hi")])
    ]
    #expect(whelkLatestAssistantText(transcript) == nil)
    #expect(whelkLatestAssistantText(TranscriptState()) == nil)
  }
}
