import Foundation
import Testing
import WhelkKit

@testable import Whelk

@Suite("Usage fold")
struct UsageFoldTests {

  private func foldStore(_ store: ConversationStore) throws -> [ModelMetrics] {
    try #require(foldMetrics(events: try RustProjector.timedForCore(try store.allEvents())))
  }

  @Test("an unreadable log refuses rather than reading as empty")
  func unreadableRefuses() throws {
    let refused = foldMetrics(events: [
      TimedEvent(timestampMs: 1, eventJson: "{not json")
    ])
    #expect(refused == nil)
    #expect(
      foldMetrics(events: [])?.isEmpty == true, "an empty log folds, successfully, to nothing")
  }

  @Test("a turn written to the store comes back as usage")
  func aTurnBecomesUsage() throws {
    let store = ConversationStore(
      record: try WhelkRecord.inMemory(), projector: RustProjector())
    let conversation = try store.createConversation(title: "c")
    let id = MessageID("m1")

    let events: [SessionEvent] = [
      .messageStart(MessageStart(messageID: id, role: .assistant, model: "gpt-4o")),
      .messageDelta(MessageDelta(messageID: id, text: "hello")),
      .messageEnd(
        MessageEnd(
          messageID: id,
          stopReason: .natural,
          usage: TokenUsage(promptTokens: 30, completionTokens: 70)
        )),
    ]
    try store.appendBatch(events, to: conversation.id)

    let metrics = try foldStore(store)
    #expect(metrics.count == 1)
    #expect(metrics[0].model == "gpt-4o")
    #expect(metrics[0].turns == 1)
    #expect(metrics[0].promptTokens == 30)
    #expect(metrics[0].completionTokens == 70)
    #expect(metrics[0].latencySampleCount == 1, "the stored timestamp reached the fold")
  }

  @Test("a token count beyond a UInt32 is priced rather than trapped")
  func hugeCountIsPriced() throws {
    let spend = ModelPricing.spend(
      model: "gpt-4o", promptTokens: 9_999_999_999, completionTokens: 0)
    #expect(spend != nil)
    #expect((spend ?? 0) > 24_000)
  }

  @Test("a sub-cent estimate keeps its digits and its tilde")
  func subCentEstimate() throws {
    let spend = try #require(
      ModelPricing.spend(model: "gpt-4o", promptTokens: 1_000, completionTokens: 0))
    #expect(spend < 0.01)
    #expect((spend - 0.0025).magnitude < 1e-9)
  }
}
