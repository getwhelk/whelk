import Foundation
import Testing

@testable import Whelk
@testable import WhelkKit

struct LogRepairParityTests {
  private let cutOff = "This response was cut off."
  private let noReply = "Whelk closed before the model replied."

  private func userTurn(_ id: String) -> [SessionEvent] {
    [
      .messageStart(MessageStart(messageID: MessageID(id), role: .user)),
      .messageDelta(MessageDelta(messageID: MessageID(id), text: "hello")),
      .messageEnd(MessageEnd(messageID: MessageID(id), stopReason: .natural)),
    ]
  }

  private func interruptedReply(_ id: String) -> [SessionEvent] {
    [
      .messageStart(MessageStart(messageID: MessageID(id), role: .assistant)),
      .messageDelta(MessageDelta(messageID: MessageID(id), text: "partial")),
    ]
  }

  private func runningCommand(_ messageID: String, lines: Int) -> [SessionEvent] {
    [
      .toolCallStart(
        ToolCallStart(toolCallID: ToolCallID("t1"), messageID: MessageID(messageID), name: "bash"))
    ]
      + (0..<lines).map { index in
        .toolCallOutput(
          ToolCallOutput(
            toolCallID: ToolCallID("t1"),
            text: "line \(index) é \(String(repeating: "x", count: 97))\n"))
      }
  }

  private var logs: [(name: String, events: [SessionEvent])] {
    [
      ("a reply cut off mid-stream", userTurn("u1") + interruptedReply("a1")),
      ("a prompt with no reply yet", userTurn("u1")),
      (
        "a turn that finished but lost its done",
        userTurn("u1") + interruptedReply("a1")
          + [.messageEnd(MessageEnd(messageID: MessageID("a1"), stopReason: .natural))]
      ),
      ("an empty log", []),
      (
        "a command that streams output while it runs",
        userTurn("u1") + interruptedReply("a1") + runningCommand("a1", lines: 400)
      ),
      (
        "a command whose output the result replaced",
        userTurn("u1") + interruptedReply("a1") + runningCommand("a1", lines: 3)
          + [
            .toolCallEnd(
              ToolCallEnd(toolCallID: ToolCallID("t1"), status: .completed, result: "ok"))
          ]
      ),
      (
        "two turns, the second interrupted",
        userTurn("u1") + interruptedReply("a1")
          + [
            .messageEnd(MessageEnd(messageID: MessageID("a1"), stopReason: .natural)),
            .done(Done()),
          ]
          + userTurn("u2") + interruptedReply("a2")
      ),
    ]
  }

  @Test("the core and WhelkKit's mirror append the same terminals")
  func terminalsMatch() throws {
    for (name, events) in logs {
      let fromCore = try repairTerminalEvents(
        eventJson: RustProjector.encodeForCore(events), cutOffMessage: cutOff,
        noReplyMessage: noReply
      ).map { try JSONDecoder().decode(SessionEvent.self, from: Data($0.utf8)) }
      let fromMirror = ConversationProjection.repairTerminalEvents(
        for: ConversationProjection.reduce(events),
        cutOff: cutOff,
        noReply: noReply
      )
      #expect(fromCore == fromMirror, "\(name): the two disagree on what to append")
    }
  }

  @Test("the core and WhelkKit's mirror fold to the same state")
  func foldsMatch() throws {
    let core = RustProjector()
    for (name, events) in logs {
      let at = Date(timeIntervalSince1970: 1_700_000_000)
      let records = events.enumerated().map { index, event in
        EventRecord(
          conversationID: ConversationID("c1"), seq: Int64(index + 1), timestamp: at, event: event)
      }
      let fromCore = try core.reduce(records)
      let fromMirror = ConversationProjection.reduce(
        events, at: records.map { Int64(($0.timestamp.timeIntervalSince1970 * 1000).rounded()) })
      #expect(fromCore == fromMirror, "\(name): the two folds disagree")
    }
  }

  @Test("the core refuses a log it cannot read, distinguishably")
  func theCoreRefusesDistinguishably() {
    #expect(foldEventLog(events: [TimedEvent(timestampMs: nil, eventJson: "not json")]).isEmpty)
    #expect(
      repairTerminalEvents(
        eventJson: ["not json"], cutOffMessage: cutOff, noReplyMessage: noReply
      ).isEmpty)

    #expect(!foldEventLog(events: []).isEmpty)
    #expect(
      !repairTerminalEvents(
        eventJson: [], cutOffMessage: cutOff, noReplyMessage: noReply
      ).isEmpty)
  }

  @Test("a refusal reaches the caller as an error, not as another opinion")
  func refusalTravels() throws {
    struct RefusingProjector: Projector {
      func reduce(_ records: [EventRecord]) throws -> TranscriptState {
        throw LogDecodeError(detail: "refused")
      }
    }
    let store = ConversationStore(
      record: try WhelkRecord.inMemory(), projector: RefusingProjector()
    )
    let conversation = try store.createConversation(title: "wedged")
    #expect(throws: LogDecodeError.self) {
      _ = try store.transcript(for: conversation.id)
    }
  }
}
