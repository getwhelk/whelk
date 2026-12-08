import Foundation
import Testing

@testable import WhelkKit

@Suite("Work turn progress")
struct TurnProgressTests {
  private func assistant(
    started: Int64?,
    firstDelta: Int64? = nil,
    ended: Int64? = nil,
    outputTokens: UInt32? = nil,
    completionTokens: Int? = nil,
    stopReason: StopReason? = nil
  ) -> TranscriptMessage {
    TranscriptMessage(
      id: MessageID("a1"),
      role: .assistant,
      stopReason: stopReason,
      usage: completionTokens.map { TokenUsage(completionTokens: $0) },
      startedAtMs: started,
      firstDeltaAtMs: firstDelta,
      endedAtMs: ended,
      outputTokens: outputTokens
    )
  }

  @Test("before the first token the label is the elapsed time")
  func processing() {
    let message = assistant(started: 1_000)
    #expect(message.progressLabel(nowMs: 3_000) == "2.0s")
    #expect(message.progress(nowMs: 3_000)?.finished == false)
  }

  @Test("while generating the label shows the live count and rate")
  func generating() {
    let message = assistant(started: 1_000, firstDelta: 1_200, outputTokens: 10)
    #expect(message.progressLabel(nowMs: 3_200) == "10 tok · 5 tok/s")
  }

  @Test("on completion the final usage and the generation window set the rate")
  func completed() {
    let message = assistant(
      started: 1_000, firstDelta: 1_200, ended: 2_200, outputTokens: 10, completionTokens: 20,
      stopReason: .natural)
    #expect(message.progressLabel(nowMs: 9_999) == "20 tok · 20 tok/s")
  }

  @Test("a stopped turn reads as stopped, never as nothing")
  func stopped() {
    let message = assistant(
      started: 1_000, firstDelta: 1_200, ended: 2_200, outputTokens: 10, stopReason: .cancelled)
    #expect(message.progressLabel(nowMs: 9_999) == "Stopped")
  }

  @Test("a user message has no progress")
  func userHasNoProgress() {
    let message = TranscriptMessage(id: MessageID("u1"), role: .user, startedAtMs: 1)
    #expect(message.progress(nowMs: 2) == nil)
  }
}
