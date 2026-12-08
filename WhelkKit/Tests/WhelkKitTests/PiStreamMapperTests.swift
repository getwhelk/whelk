import Foundation
import Testing

@testable import WhelkKit

private func piFixtureLines(_ name: String) throws -> [String] {
  let url = try #require(
    Bundle.module.url(forResource: name, withExtension: "jsonl", subdirectory: "Fixtures/Pi"),
    "missing fixture \(name).jsonl"
  )
  let text = try String(contentsOf: url, encoding: .utf8)
  return text.split(separator: "\n", omittingEmptySubsequences: true).map(String.init)
}

private func mapPi(_ name: String) throws -> [SessionEvent] {
  var mapper = PiStreamMapper()
  var events: [SessionEvent] = []
  for line in try piFixtureLines(name) {
    events += mapper.map(line)
  }
  events += mapper.finish(outcome: .completed)
  return events
}

private func m(_ id: String) -> MessageID { MessageID(id) }

@Suite("pi stream mapper")
struct PiStreamMapperTests {

  @Test("a text turn: start, deltas, natural end with usage, done")
  func textTurn() throws {
    let events = try mapPi("text_turn")
    #expect(
      events == [
        .messageStart(
          MessageStart(messageID: m("pi-msg-1"), role: .assistant, model: "qwen3-coder-next-mlx")),
        .messageDelta(MessageDelta(messageID: m("pi-msg-1"), channel: .text, text: "Hello")),
        .messageDelta(MessageDelta(messageID: m("pi-msg-1"), channel: .text, text: " world")),
        .messageEnd(
          MessageEnd(
            messageID: m("pi-msg-1"),
            stopReason: .natural,
            usage: TokenUsage(promptTokens: 100, completionTokens: 5, totalTokens: 105)
          )),
        .done(Done()),
      ])
  }

  @Test("a tool turn: first message closes .toolUse, tool call brackets the run, usage accumulates")
  func toolTurn() throws {
    let events = try mapPi("tool_turn")
    #expect(
      events == [
        .messageStart(MessageStart(messageID: m("pi-msg-1"), role: .assistant, model: "m")),
        .messageDelta(
          MessageDelta(messageID: m("pi-msg-1"), channel: .text, text: "Let me check.")),
        .toolCallStart(
          ToolCallStart(toolCallID: ToolCallID("call_1"), messageID: m("pi-msg-1"), name: "bash")),
        .toolCallUpdate(
          ToolCallUpdate(
            toolCallID: ToolCallID("call_1"), argumentsFragment: #"{"command":"echo HELLO_PI"}"#)),
        .toolCallEnd(
          ToolCallEnd(toolCallID: ToolCallID("call_1"), status: .completed, result: "HELLO_PI")),
        .messageEnd(MessageEnd(messageID: m("pi-msg-1"), stopReason: .toolUse)),
        .messageStart(MessageStart(messageID: m("pi-msg-2"), role: .assistant, model: "m")),
        .messageDelta(MessageDelta(messageID: m("pi-msg-2"), channel: .text, text: "Done.")),
        .messageEnd(
          MessageEnd(
            messageID: m("pi-msg-2"),
            stopReason: .natural,
            usage: TokenUsage(promptTokens: 200, completionTokens: 13, totalTokens: 213)
          )),
        .done(Done()),
      ])
  }

  @Test("a select dialog maps to a permission request with allow/always/deny options and cwd")
  func permission() throws {
    let events = try mapPi("permission")
    #expect(
      events == [
        .messageStart(MessageStart(messageID: m("pi-msg-1"), role: .assistant, model: "m")),
        .permissionRequest(
          PermissionRequest(
            requestID: PermissionRequestID("perm-1"),
            title: "Allow bash command?",
            options: [
              PermissionOption(
                id: PermissionOptionID("Allow once"), label: "Allow once", kind: .allow),
              PermissionOption(
                id: PermissionOptionID("Always allow"), label: "Always allow", kind: .allowAlways),
              PermissionOption(
                id: PermissionOptionID("Don't allow"), label: "Don't allow", kind: .deny),
            ],
            workingDirectory: "/w/repo"
          )),
        .messageEnd(MessageEnd(messageID: m("pi-msg-1"), stopReason: .natural)),
        .done(Done()),
      ])
  }

  @Test("an assistant error event ends the turn .error and marks sawError")
  func errorTurn() throws {
    let events = try mapPi("error")
    #expect(
      events == [
        .messageStart(MessageStart(messageID: m("pi-msg-1"), role: .assistant, model: "m")),
        .messageDelta(MessageDelta(messageID: m("pi-msg-1"), channel: .text, text: "partial")),
        .error(
          SessionError(
            code: .server,
            message: "The agent reported an error.",
            underlying: "pi assistant error (error)",
            messageID: m("pi-msg-1"),
            messageKey: .agentReportedError
          )),
        .messageEnd(MessageEnd(messageID: m("pi-msg-1"), stopReason: .error)),
        .done(Done()),
      ])
  }

  @Test("finish(.cancelled) before settle closes the open message .cancelled + done")
  func cancelledMidTurn() throws {
    var mapper = PiStreamMapper()
    var events: [SessionEvent] = []
    for line in try piFixtureLines("text_turn").prefix(6) {
      events += mapper.map(line)
    }
    events += mapper.finish(outcome: .cancelled)
    #expect(events.last == .done(Done()))
    #expect(
      events.contains(.messageEnd(MessageEnd(messageID: m("pi-msg-1"), stopReason: .cancelled))))
    #expect(mapper.sawSettled)
  }

  @Test("JSONLParser → PiStreamMapper composes byte-for-byte")
  func composesOverRawBytes() throws {
    let url = try #require(
      Bundle.module.url(
        forResource: "tool_turn", withExtension: "jsonl", subdirectory: "Fixtures/Pi"))
    let data = try Data(contentsOf: url)

    var parser = JSONLParser()
    var mapper = PiStreamMapper()
    var events: [SessionEvent] = []
    for byte in data {
      for line in parser.feed(CollectionOfOne(byte)) {
        events += mapper.map(line)
      }
    }
    for line in parser.finish() { events += mapper.map(line) }

    #expect(events == (try mapPi("tool_turn")))
  }
}
