import Foundation
import Testing

@testable import WhelkKit

@Suite("SessionEvent coding")
struct SessionEventCodingTests {

  static let samples: [SessionEvent] = [
    .messageStart(MessageStart(messageID: MessageID("m1"), role: .assistant, model: "qwen3-30b")),
    .messageStart(
      MessageStart(messageID: MessageID("m9"), role: .user, supersedes: MessageID("m2"))),
    .messageDelta(MessageDelta(messageID: MessageID("m1"), text: "Hello", outputTokens: 12)),
    .messageDelta(MessageDelta(messageID: MessageID("m1"), channel: .reasoning, text: "thinking…")),
    .messageEnd(
      MessageEnd(
        messageID: MessageID("m1"),
        stopReason: .natural,
        usage: TokenUsage(promptTokens: 12, completionTokens: 345, totalTokens: 357)
      )),
    .messageEnd(MessageEnd(messageID: MessageID("m1"), stopReason: .cancelled)),
    .toolCallStart(
      ToolCallStart(toolCallID: ToolCallID("t1"), messageID: MessageID("m1"), name: "get_weather")),
    .toolCallStart(
      ToolCallStart(
        toolCallID: ToolCallID("t2"),
        messageID: MessageID("m1"),
        name: "github.list_prs",
        source: ToolSource(connectorID: "github", badged: true)
      )),
    .toolCallUpdate(
      ToolCallUpdate(toolCallID: ToolCallID("t1"), argumentsFragment: "{\"city\":\"Por")),
    .toolCallEnd(ToolCallEnd(toolCallID: ToolCallID("t1"), status: .completed)),
    .permissionRequest(
      PermissionRequest(
        requestID: PermissionRequestID("p1"),
        toolCallID: ToolCallID("t1"),
        title: "Run `rm -rf build`?",
        detail: "in ~/Projects/whelk",
        options: [
          PermissionOption(id: PermissionOptionID("allow"), label: "Allow", kind: .allow),
          PermissionOption(id: PermissionOptionID("deny"), label: "Deny", kind: .deny),
        ]
      )),
    .permissionResolved(
      PermissionResolved(
        requestID: PermissionRequestID("p1"),
        resolution: .withdrawn
      )),
    .error(
      SessionError(
        code: .network,
        message: "Can't reach your server — is your VPN connected?",
        underlying: "NSURLErrorDomain -1004",
        messageID: MessageID("m1")
      )),
    .done(Done()),
    .agentBoundary(
      AgentBoundary(
        armed: true,
        harness: "opencode",
        host: "http://gpu-box:41234",
        workspace: "~/whelk",
        sessionId: "sess_123",
        seededFromTranscript: true
      )),
    .agentBoundary(AgentBoundary(armed: false)),
  ]

  @Test("round-trips through JSON", arguments: samples)
  func roundTrip(event: SessionEvent) throws {
    let data = try JSONEncoder().encode(event)
    let decoded = try JSONDecoder().decode(SessionEvent.self, from: data)
    #expect(decoded == event)
  }

  @Test("wire format is stable — golden decode")
  func goldenDecode() throws {
    let json = """
      {"type":"message_delta","message_id":"m1","channel":"text","text":"Hi"}
      """
    let decoded = try JSONDecoder().decode(SessionEvent.self, from: Data(json.utf8))
    #expect(decoded == .messageDelta(MessageDelta(messageID: MessageID("m1"), text: "Hi")))
  }

  @Test("wire format is stable — golden encode keys")
  func goldenEncodeKeys() throws {
    let event = SessionEvent.messageEnd(
      MessageEnd(
        messageID: MessageID("m1"),
        stopReason: .toolUse,
        usage: TokenUsage(promptTokens: 1, completionTokens: 2, totalTokens: 3)
      ))
    let data = try JSONEncoder().encode(event)
    let object = try #require(try JSONSerialization.jsonObject(with: data) as? [String: Any])
    #expect(object["type"] as? String == "message_end")
    #expect(object["message_id"] as? String == "m1")
    #expect(object["stop_reason"] as? String == "tool_use")
    let usage = try #require(object["usage"] as? [String: Any])
    #expect(usage["prompt_tokens"] as? Int == 1)
    #expect(usage["completion_tokens"] as? Int == 2)
    #expect(usage["total_tokens"] as? Int == 3)
  }

  @Test("MessageStart.server persists when present and is omitted when absent")
  func serverPersistence() throws {
    let withServer = SessionEvent.messageStart(
      MessageStart(
        messageID: MessageID("m1"), role: .assistant, model: "qwen3-30b", server: "gpu-box")
    )
    let data = try JSONEncoder().encode(withServer)
    let object = try #require(try JSONSerialization.jsonObject(with: data) as? [String: Any])
    #expect(object["server"] as? String == "gpu-box")
    #expect(try JSONDecoder().decode(SessionEvent.self, from: data) == withServer)

    let noServer = SessionEvent.messageStart(
      MessageStart(messageID: MessageID("m1"), role: .assistant, model: "qwen3-30b")
    )
    let bare = try #require(
      try JSONSerialization.jsonObject(with: try JSONEncoder().encode(noServer)) as? [String: Any]
    )
    #expect(bare["server"] == nil)
  }

  @Test("unknown event types decode to unrecognized, not a failure")
  func unknownType() throws {
    let json = """
      {"type":"holographic_frame","frame_id":"f1","payload":{"x":1}}
      """
    let decoded = try JSONDecoder().decode(SessionEvent.self, from: Data(json.utf8))
    #expect(decoded.typeTag == "holographic_frame")
    guard case .unrecognized = decoded else {
      Issue.record("expected an unrecognized event, got \(decoded)")
      return
    }
  }

  @Test("an unrecognized event re-encodes verbatim")
  func unknownTypeRoundTrips() throws {
    let json = """
      {"type":"holographic_frame","frame_id":"f1","payload":{"x":1}}
      """
    let decoded = try JSONDecoder().decode(SessionEvent.self, from: Data(json.utf8))
    let reEncoded =
      try JSONSerialization.jsonObject(
        with: try JSONEncoder().encode(decoded)
      ) as? [String: Any]
    #expect(reEncoded?["type"] as? String == "holographic_frame")
    #expect(reEncoded?["frame_id"] as? String == "f1")
    #expect((reEncoded?["payload"] as? [String: Any])?["x"] as? Int == 1)

    let again = try JSONDecoder().decode(
      SessionEvent.self, from: try JSONEncoder().encode(decoded)
    )
    #expect(again == decoded)
  }

  @Test("a value this build has no name for reads as unknown, and the event still lands")
  func unknownValueFixtures() throws {
    let url = try #require(
      Bundle.module.url(
        forResource: "unknown-values", withExtension: "jsonl", subdirectory: "Fixtures/wire"
      ),
      "missing shared unknown-value fixtures"
    )
    let lines = try String(contentsOf: url, encoding: .utf8)
      .split(whereSeparator: \.isNewline)
      .filter { !$0.isEmpty }
    #expect(lines.count == 5)
    for line in lines {
      let decoded = try JSONDecoder().decode(SessionEvent.self, from: Data(line.utf8))
      switch decoded {
      case .messageStart(let start): #expect(start.role == .unknown)
      case .messageDelta(let delta): #expect(delta.channel == .unknown)
      case .messageEnd(let end): #expect(end.stopReason == .unknown)
      case .toolCallEnd(let end): #expect(end.status == .unknown)
      case .error(let error): #expect(error.code == .unknown)
      default: Issue.record("\(line) decoded as \(decoded), not its named event")
      }
    }
  }

  @Test("unknown events round-trip verbatim")
  func unknownEventFixtures() throws {
    let url = try #require(
      Bundle.module.url(
        forResource: "unknown-events", withExtension: "jsonl", subdirectory: "Fixtures/wire"
      ),
      "missing shared unknown-event fixtures"
    )
    let lines = try String(contentsOf: url, encoding: .utf8)
      .split(whereSeparator: \.isNewline)
      .filter { !$0.isEmpty }
    #expect(lines.count == 5)

    for line in lines {
      let data = Data(line.utf8)
      let decoded = try JSONDecoder().decode(SessionEvent.self, from: data)
      guard case .unrecognized = decoded else {
        Issue.record("this build now recognizes \(line), so it is no longer an unknown-event case")
        continue
      }
      let before = try JSONSerialization.jsonObject(with: data) as? NSDictionary
      let after =
        try JSONSerialization.jsonObject(
          with: try JSONEncoder().encode(decoded)
        ) as? NSDictionary
      #expect(before == after, "fields were lost re-encoding \(line)")
    }
  }

  @Test("samples exercise the full tag vocabulary")
  func typeTagCoverage() {
    let tags = Set(Self.samples.map(\.typeTag))
    #expect(
      tags == [
        "message_start", "message_delta", "message_end",
        "tool_call_start", "tool_call_update", "tool_call_end",
        "permission_request", "permission_resolved", "error", "done", "agent_boundary",
      ])
  }

  @Test("shared wire fixtures decode and round-trip to the same canonical bytes")
  func sharedWireFixtures() throws {
    let url = try #require(
      Bundle.module.url(
        forResource: "samples", withExtension: "jsonl", subdirectory: "Fixtures/wire"),
      "missing shared wire fixtures"
    )
    let lines = try String(contentsOf: url, encoding: .utf8)
      .split(whereSeparator: \.isNewline)
      .filter { !$0.isEmpty }
    #expect(lines.count == 51)

    for line in lines {
      let data = Data(line.utf8)
      let event = try JSONDecoder().decode(SessionEvent.self, from: data)
      let reencoded = try JSONEncoder().encode(event)
      let canonical = try #require(try JSONSerialization.jsonObject(with: data) as? [String: Any])
      let actual = try #require(try JSONSerialization.jsonObject(with: reencoded) as? [String: Any])
      #expect(
        NSDictionary(dictionary: canonical).isEqual(to: actual),
        "round-trip diverged from the canonical bytes for \(event.typeTag): \(line)"
      )
    }
  }
}

@Suite("Structured tool results")
struct ToolResultPartTests {

  private func roundTrip(_ part: ToolResultPart) throws -> ToolResultPart {
    let data = try JSONEncoder().encode(part)
    return try JSONDecoder().decode(ToolResultPart.self, from: data)
  }

  @Test("a diff keeps its path and its diff, rather than becoming characters")
  func diffRoundTrips() throws {
    let part = ToolResultPart.diff(path: "src/main.rs", diff: "@@ -1 +1 @@\n-old\n+new")
    #expect(try roundTrip(part) == part)
  }

  @Test("terminal output keeps its command and exit code")
  func terminalRoundTrips() throws {
    let part = ToolResultPart.terminal(command: "uname -a", output: "Darwin", exitCode: 0)
    #expect(try roundTrip(part) == part)
    let bare = ToolResultPart.terminal(command: nil, output: "out", exitCode: nil)
    #expect(try roundTrip(bare) == bare)
  }

  @Test("an unknown kind decodes as text rather than failing")
  func unknownKindDegrades() throws {
    let json = Data(#"{"kind":"future-thing","text":"still readable"}"#.utf8)
    #expect(try JSONDecoder().decode(ToolResultPart.self, from: json) == .text("still readable"))
  }

  @Test("the flat string survives beside the structured form")
  func flatFormRemains() throws {
    let end = ToolCallEnd(
      toolCallID: ToolCallID("t1"),
      status: .completed,
      result: "what old logs contain",
      parts: [.text("what new ones add")]
    )
    let decoded = try JSONDecoder().decode(
      ToolCallEnd.self, from: try JSONEncoder().encode(end)
    )
    #expect(decoded.result == "what old logs contain")
    #expect(decoded.parts == [.text("what new ones add")])
  }
}

@Suite("The shared wire fixture's coverage")
struct WireFixtureCoverageTests {
  @Test("every event type appears in the fixture, and nothing else does")
  func fixtureCoversEveryEventType() throws {
    let url = try #require(
      Bundle.module.url(
        forResource: "samples", withExtension: "jsonl", subdirectory: "Fixtures/wire"
      ))
    let lines = try String(contentsOf: url, encoding: .utf8)
      .split(separator: "\n")
      .filter { !$0.trimmingCharacters(in: .whitespaces).isEmpty }

    var seen: Set<String> = []
    for line in lines {
      let object = try JSONSerialization.jsonObject(with: Data(line.utf8))
      let tag = try #require((object as? [String: Any])?["type"] as? String)
      seen.insert(tag)
    }
    #expect(
      seen
        == Set([
          "message_start",
          "message_delta",
          "message_end",
          "tool_call_start",
          "tool_call_update",
          "tool_call_output",
          "tool_call_end",
          "child_session_start",
          "child_session_end",
          "child_session_waiting",
          "permission_request",
          "permission_resolved",
          "error",
          "done",
          "agent_boundary",
          "prompt_queued",
          "prompt_dequeued",
          "turn_accepted",
          "context_snapshot",
          "verdict",
          "card_edit",
          "hunk_reverted",
          "council_start",
          "council_review",
          "council_end",
        ]))
  }
}
