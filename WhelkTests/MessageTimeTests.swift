import Foundation
import Testing

@testable import Whelk
@testable import WhelkKit

@Suite("A message's time")
struct MessageTimeTests {

  private let at = Date(timeIntervalSince1970: 1_700_000_000)

  private func record(_ event: SessionEvent, seq: Int64, at when: Date) -> EventRecord {
    EventRecord(conversationID: ConversationID("c1"), seq: seq, timestamp: when, event: event)
  }

  @Test("a message takes the time of its first event, not its last")
  func takesTheFirstEventsTime() throws {
    let id = MessageID("m1")
    let log = [
      record(.messageStart(MessageStart(messageID: id, role: .assistant)), seq: 1, at: at),
      record(
        .messageDelta(MessageDelta(messageID: id, text: "Hello")), seq: 2,
        at: at.addingTimeInterval(30)),
      record(
        .messageEnd(MessageEnd(messageID: id, stopReason: .natural)), seq: 3,
        at: at.addingTimeInterval(120)),
    ]

    let state = try RustProjector().reduce(log)
    #expect(state.messages[0].startedAt == at)
  }

  @Test("each message keeps its own time")
  func eachMessageKeepsItsOwn() throws {
    let user = MessageID("u1")
    let assistant = MessageID("a1")
    let log = [
      record(.messageStart(MessageStart(messageID: user, role: .user)), seq: 1, at: at),
      record(
        .messageEnd(MessageEnd(messageID: user, stopReason: .natural)), seq: 2,
        at: at.addingTimeInterval(1)),
      record(
        .messageStart(MessageStart(messageID: assistant, role: .assistant)), seq: 3,
        at: at.addingTimeInterval(9)),
      record(
        .messageEnd(MessageEnd(messageID: assistant, stopReason: .natural)), seq: 4,
        at: at.addingTimeInterval(12)),
    ]

    let state = try RustProjector().reduce(log)
    #expect(state.messages[0].startedAt == at)
    #expect(state.messages[1].startedAt == at.addingTimeInterval(9))
  }

  @Test("the Swift mirror fold reports no time rather than inventing one")
  func theSwiftFoldHasNoTime() {
    let state = ConversationProjection.reduce([
      .messageStart(MessageStart(messageID: MessageID("m1"), role: .assistant))
    ])
    #expect(state.messages[0].startedAt == nil)
    #expect(state.messages[0].startedAtMs == nil)
  }

  @Test("the time survives the batched fold the live transcript actually uses")
  func survivesTheResumableFold() throws {
    let id = MessageID("m1")
    let log = [
      record(.messageStart(MessageStart(messageID: id, role: .assistant)), seq: 1, at: at),
      record(
        .messageDelta(MessageDelta(messageID: id, text: "Hello")), seq: 2,
        at: at.addingTimeInterval(30)),
    ]

    let fold = try #require(RustProjector().makeResumableFold())
    var state = TranscriptState()
    for record in log { state = try fold.apply([try record.foldRow()]) }

    #expect(state.messages[0].startedAt == at)
    #expect(state.messages[0].startedAt == (try RustProjector().reduce(log)).messages[0].startedAt)
  }

  @Test("milliseconds are what is stored, and the Date is derived from them")
  func theStoredValueIsMilliseconds() throws {
    let id = MessageID("m1")
    let log = [
      record(.messageStart(MessageStart(messageID: id, role: .assistant)), seq: 1, at: at)
    ]

    let message = try RustProjector().reduce(log).messages[0]
    #expect(message.startedAtMs == 1_700_000_000_000)
    #expect(message.startedAt == Date(timeIntervalSince1970: 1_700_000_000))
  }
}
