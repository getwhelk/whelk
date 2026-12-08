import Foundation
import Testing

@testable import Whelk
@testable import WhelkKit

@Suite("The live transcript folds in patches")
struct ResumableFoldPatchTests {

  private func log() -> [EventRecord] {
    let events: [SessionEvent] = [
      .messageStart(MessageStart(messageID: MessageID("u1"), role: .user)),
      .messageDelta(MessageDelta(messageID: MessageID("u1"), text: "ask")),
      .messageEnd(MessageEnd(messageID: MessageID("u1"), stopReason: .natural)),
      .messageStart(MessageStart(messageID: MessageID("a1"), role: .assistant)),
      .messageDelta(MessageDelta(messageID: MessageID("a1"), text: "first ")),
      .messageDelta(MessageDelta(messageID: MessageID("a1"), text: "try")),
      .messageStart(
        MessageStart(
          messageID: MessageID("a2"), role: .assistant, supersedes: MessageID("a1"))),
      .messageDelta(MessageDelta(messageID: MessageID("a2"), text: "second")),
      .messageEnd(MessageEnd(messageID: MessageID("a2"), stopReason: .natural)),
      .done(Done()),
      .messageStart(MessageStart(messageID: MessageID("u2"), role: .user)),
      .messageDelta(MessageDelta(messageID: MessageID("u2"), text: "more")),
      .messageDelta(MessageDelta(messageID: MessageID("u2"), text: " and more")),
    ]
    return events.enumerated().map { index, event in
      EventRecord(
        conversationID: ConversationID("c1"), seq: Int64(index + 1),
        timestamp: Date(timeIntervalSince1970: 1_700_000_000 + Double(index)), event: event)
    }
  }

  @Test("each patch, spliced in order, equals a full fold at every prefix")
  func everyPrefixMatchesAFullFold() throws {
    let records = log()
    let fold = try #require(RustProjector().makeResumableFold())
    for end in 1...records.count {
      let state = try fold.apply([try records[end - 1].foldRow()])
      #expect(state == (try RustProjector().reduce(Array(records[..<end]))), "prefix \(end)")
    }
  }

  @Test("an empty batch keeps the held transcript whole")
  func anEmptyBatchKeepsTheTranscript() throws {
    let records = log()
    let fold = try #require(RustProjector().makeResumableFold())
    let held = try fold.apply(try records.map { try $0.foldRow() })
    #expect(try fold.apply([]) == held)
  }
}
