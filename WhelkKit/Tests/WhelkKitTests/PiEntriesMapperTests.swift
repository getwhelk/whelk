import Foundation
import Testing

@testable import WhelkKit

private func m(_ id: String) -> MessageID { MessageID(id) }

private func replay(_ entries: String, superseding: [MessageID]) throws -> [SessionEvent] {
  let response =
    #"{"command":"get_entries","id":"r","success":true,"data":{"entries":"#
    + entries + "}}"
  let answer = try #require(
    piEntries(response: response, superseding: superseding.map(\.rawValue)))
  return SessionEvent.fromCore(answer.events)
}

@Suite("pi entries mapper")
struct PiEntriesMapperTests {
  @Test(
    "assistant text+toolCall, a toolResult, a final assistant text — only the first message supersedes"
  )
  func fullBackfill() throws {
    let events = try replay(
      #"[{"type":"message","id":"e1","parentId":null,"message":{"role":"assistant","content":[{"type":"text","text":"Let me check."},{"type":"toolCall","id":"call_1","name":"bash","arguments":{"command":"echo hi"}}],"model":"m","stopReason":"toolUse","usage":{"input":80,"output":10}}},{"type":"message","id":"e2","parentId":"e1","message":{"role":"toolResult","content":[{"type":"text","text":"HELLO"}],"toolCallId":"call_1","toolName":"bash","isError":false}},{"type":"message","id":"e3","parentId":"e2","message":{"role":"assistant","content":[{"type":"text","text":"Done."}],"model":"m","stopReason":"stop","usage":{"input":120,"output":3}}}]"#,
      superseding: [m("turn-msg")])

    #expect(
      events == [
        .messageStart(
          MessageStart(messageID: m("e1"), role: .assistant, model: "m", supersedes: m("turn-msg"))),
        .messageDelta(MessageDelta(messageID: m("e1"), channel: .text, text: "Let me check.")),
        .toolCallStart(
          ToolCallStart(toolCallID: ToolCallID("call_1"), messageID: m("e1"), name: "bash")),
        .toolCallUpdate(
          ToolCallUpdate(
            toolCallID: ToolCallID("call_1"), argumentsFragment: #"{"command":"echo hi"}"#)),
        .messageEnd(
          MessageEnd(
            messageID: m("e1"), stopReason: .toolUse,
            usage: TokenUsage(promptTokens: 80, completionTokens: 10, totalTokens: 90)
          )),
        .toolCallEnd(
          ToolCallEnd(toolCallID: ToolCallID("call_1"), status: .completed, result: "HELLO")),
        .messageStart(MessageStart(messageID: m("e3"), role: .assistant, model: "m")),
        .messageDelta(MessageDelta(messageID: m("e3"), channel: .text, text: "Done.")),
        .messageEnd(
          MessageEnd(
            messageID: m("e3"), stopReason: .natural,
            usage: TokenUsage(promptTokens: 120, completionTokens: 3, totalTokens: 123)
          )),
        .done(Done()),
      ])
  }

  @Test("user entries produce nothing — Whelk owns user messages")
  func userEntriesSkipped() throws {
    #expect(
      try replay(
        #"[{"type":"message","id":"u1","message":{"role":"user","content":"hi"}}]"#,
        superseding: []) == [])
  }

  @Test("non-message entry types are ignored")
  func nonMessageEntriesIgnored() throws {
    #expect(try replay(#"[{"type":"compaction","id":"c1"}]"#, superseding: []) == [])
  }

  @Test("a multi-message dropped turn supersedes every streamed message, positionally")
  func multiMessageSupersede() throws {
    let events = try replay(
      #"[{"type":"message","id":"e1","message":{"role":"assistant","content":[{"type":"text","text":"one"}],"model":"m","stopReason":"toolUse"}},{"type":"message","id":"e2","message":{"role":"assistant","content":[{"type":"text","text":"two"}],"model":"m","stopReason":"stop"}}]"#,
      superseding: [m("live-1"), m("live-2")])

    let starts = events.compactMap { event -> MessageStart? in
      if case .messageStart(let start) = event { return start }
      return nil
    }
    #expect(starts.count == 2)
    #expect(starts[0].messageID == m("e1"))
    #expect(starts[0].supersedes == m("live-1"))
    #expect(starts[1].messageID == m("e2"))
    #expect(starts[1].supersedes == m("live-2"))
  }

  @Test("a backfill spanning multiple turns (stale cursor) replays only the trailing turn")
  func boundsToTrailingTurn() throws {
    let events = try replay(
      #"[{"type":"message","id":"u1","message":{"role":"user","content":"first"}},{"type":"message","id":"a1","message":{"role":"assistant","content":[{"type":"text","text":"earlier"}],"model":"m","stopReason":"stop"}},{"type":"message","id":"u2","message":{"role":"user","content":"second"}},{"type":"message","id":"a2","message":{"role":"assistant","content":[{"type":"text","text":"trailing"}],"model":"m","stopReason":"stop"}}]"#,
      superseding: [m("live-2")])

    #expect(
      events == [
        .messageStart(
          MessageStart(messageID: m("a2"), role: .assistant, model: "m", supersedes: m("live-2"))),
        .messageDelta(MessageDelta(messageID: m("a2"), channel: .text, text: "trailing")),
        .messageEnd(MessageEnd(messageID: m("a2"), stopReason: .natural)),
        .done(Done()),
      ])
  }
}
