import Foundation
import Testing

@testable import WhelkKit

private final class FakePiTransport: PiTransport, @unchecked Sendable {
  private let lines: [String]
  private let openError: PiTransportError?
  private let sendError: PiTransportError?
  private let lock = NSLock()
  private var _sent: [String] = []
  private var _closed = false

  init(lines: [String] = [], openError: PiTransportError? = nil, sendError: PiTransportError? = nil)
  {
    self.lines = lines
    self.openError = openError
    self.sendError = sendError
  }

  var sent: [String] { lock.withLock { _sent } }
  var closed: Bool { lock.withLock { _closed } }

  func open() async throws -> AsyncStream<String> {
    if let openError { throw openError }
    let lines = lines
    return AsyncStream { continuation in
      for line in lines { continuation.yield(line) }
      continuation.finish()
    }
  }

  func send(_ line: String) async throws {
    if let sendError { throw sendError }
    lock.withLock { _sent.append(line) }
  }
  func close() async { lock.withLock { _closed = true } }
}

private func loadPiLines(_ name: String) throws -> [String] {
  let url = try #require(
    Bundle.module.url(forResource: name, withExtension: "jsonl", subdirectory: "Fixtures/Pi"))
  return try String(contentsOf: url, encoding: .utf8)
    .split(separator: "\n", omittingEmptySubsequences: true).map(String.init)
}

private func collect(_ adapter: PiAdapter, _ request: ChatRequest) async -> [SessionEvent] {
  var events: [SessionEvent] = []
  for await event in adapter.stream(request) { events.append(event) }
  return events
}

private func request(_ prompt: String, messageID: String) -> ChatRequest {
  ChatRequest(
    model: "",
    messages: [ChatMessage(role: .user, content: prompt)],
    assistantMessageID: MessageID(messageID)
  )
}

@Suite("pi adapter")
struct PiAdapterTests {

  @Test("a full turn streams the mapper's events and sends the prompt")
  func fullTurn() async throws {
    let lines = try loadPiLines("text_turn")
    let transport = FakePiTransport(lines: lines)
    let adapter = PiAdapter(transport: transport)

    let events = await collect(adapter, request("hi", messageID: "turn-msg"))

    var reference = PiStreamMapper(firstMessageID: "turn-msg")
    var expected: [SessionEvent] = []
    for line in lines { expected += reference.map(line) }
    #expect(events == expected)

    #expect(transport.sent.first == PiCommand.prompt(message: "hi").jsonLine)
    #expect(
      events.first
        == .messageStart(
          MessageStart(
            messageID: MessageID("turn-msg"), role: .assistant, model: "qwen3-coder-next-mlx")))
    #expect(events.last == .done(Done()))
    #expect(transport.closed)
  }

  @Test("a channel that closes before agent_settled ends with a network error + done")
  func droppedMidTurn() async throws {
    let lines = Array(try loadPiLines("text_turn").dropLast())
    let transport = FakePiTransport(lines: lines)
    let adapter = PiAdapter(transport: transport)

    let events = await collect(adapter, request("hi", messageID: "m"))

    #expect(
      events.contains { if case .error(let error) = $0 { error.code == .network } else { false } })
    #expect(events.last == .done(Done()))
  }

  @Test("a failure to open the channel surfaces as an actionable error + done")
  func openFailure() async {
    let transport = FakePiTransport(openError: .connect("no route to host"))
    let adapter = PiAdapter(transport: transport)

    let events = await collect(adapter, request("hi", messageID: "m"))

    #expect(
      events == [
        .error(PiTransportError.connect("no route to host").sessionError(messageID: nil)),
        .done(Done()),
      ])
  }

  @Test("respond writes an extension_ui_response echoing the chosen option")
  func respondSelect() async throws {
    let transport = FakePiTransport()
    let adapter = PiAdapter(transport: transport)

    try await adapter.respond(
      to: PermissionRequestID("perm-1"), selecting: PermissionOptionID("Allow once"))

    #expect(
      transport.sent == [PiCommand.permissionSelect(id: "perm-1", value: "Allow once").jsonLine])
  }

  @Test("a confirm option (true/false) answers with a boolean, not a value")
  func respondConfirm() async throws {
    let transport = FakePiTransport()
    let adapter = PiAdapter(transport: transport)

    try await adapter.respond(
      to: PermissionRequestID("perm-2"), selecting: PermissionOptionID("true"))

    #expect(transport.sent == [PiCommand.permissionConfirm(id: "perm-2", confirmed: true).jsonLine])
  }

  @Test("steer writes a steer command to the running turn's stdin")
  func steerSendsCommand() async throws {
    let transport = FakePiTransport()
    let adapter = PiAdapter(transport: transport)

    try await adapter.steer("focus on the failing test")

    #expect(transport.sent == [PiCommand.steer(message: "focus on the failing test").jsonLine])
  }

  @Test("steer throws when the channel write fails, so the caller can warn")
  func steerPropagatesFailure() async {
    let transport = FakePiTransport(sendError: .dropped("channel closed"))
    let adapter = PiAdapter(transport: transport)

    await #expect(throws: PiTransportError.self) {
      try await adapter.steer("too late")
    }
  }

  @Test("reconcile sends a get_entries command and returns the mapped events + leafId")
  func reconcileReturnsMappedEntries() async throws {
    let response = #"""
      {"type":"response","command":"get_entries","id":"reconcile","success":true,"data":{"leafId":"e3","entries":[{"type":"message","id":"e3","parentId":"e2","message":{"role":"assistant","content":[{"type":"text","text":"Done."}],"model":"m","stopReason":"stop","usage":{"input":10,"output":2}}}]}}
      """#
    let transport = FakePiTransport(lines: [response])
    let adapter = PiAdapter(transport: transport)

    let result = try await adapter.reconcile(since: "e2", superseding: [])

    #expect(transport.sent == [PiCommand.getEntries(since: "e2", id: "reconcile").jsonLine])
    #expect(result.leafId == "e3")
    #expect(
      result.events == [
        .messageStart(MessageStart(messageID: MessageID("e3"), role: .assistant, model: "m")),
        .messageDelta(MessageDelta(messageID: MessageID("e3"), channel: .text, text: "Done.")),
        .messageEnd(
          MessageEnd(
            messageID: MessageID("e3"), stopReason: .natural,
            usage: TokenUsage(promptTokens: 10, completionTokens: 2, totalTokens: 12)
          )),
        .done(Done()),
      ])
    #expect(transport.closed)
  }

  @Test("reconcile omits since when asking for the whole log")
  func reconcileWithoutCursor() async throws {
    let response =
      #"{"type":"response","command":"get_entries","id":"reconcile","success":true,"data":{"leafId":null,"entries":[]}}"#
    let transport = FakePiTransport(lines: [response])
    let adapter = PiAdapter(transport: transport)

    let result = try await adapter.reconcile(since: nil, superseding: [])

    #expect(transport.sent == [PiCommand.getEntries(since: nil, id: "reconcile").jsonLine])
    #expect(result.events == [])
    #expect(result.leafId == nil)
  }

  @Test("reconcile throws a dropped error when the channel closes with no response")
  func reconcileDropped() async throws {
    let transport = FakePiTransport(lines: [])
    let adapter = PiAdapter(transport: transport)

    await #expect(throws: PiTransportError.self) {
      _ = try await adapter.reconcile(since: nil, superseding: [])
    }
  }

  @Test("didSettle is true after a turn reaches agent_settled")
  func didSettleTrue() async throws {
    let transport = FakePiTransport(lines: try loadPiLines("text_turn"))
    let adapter = PiAdapter(transport: transport)

    _ = await collect(adapter, request("hi", messageID: "m"))

    #expect(adapter.didSettle)
  }

  @Test("didSettle is false when the channel drops before agent_settled")
  func didSettleFalse() async throws {
    let lines = Array(try loadPiLines("text_turn").dropLast())
    let transport = FakePiTransport(lines: lines)
    let adapter = PiAdapter(transport: transport)

    _ = await collect(adapter, request("hi", messageID: "m"))

    #expect(!adapter.didSettle)
  }

  @Test("commands serialize to deterministic sorted-key JSON lines")
  func commandEncoding() {
    #expect(
      PiCommand.prompt(message: "hi \"there\"").jsonLine
        == #"{"message":"hi \"there\"","type":"prompt"}"#)
    #expect(PiCommand.abort.jsonLine == #"{"type":"abort"}"#)
    #expect(
      PiCommand.permissionConfirm(id: "x", confirmed: false).jsonLine
        == #"{"confirmed":false,"id":"x","type":"extension_ui_response"}"#)
    #expect(
      PiCommand.permissionResponse(id: "x", optionID: "false")
        == .permissionConfirm(id: "x", confirmed: false))
    #expect(
      PiCommand.permissionResponse(id: "x", optionID: "Allow once")
        == .permissionSelect(id: "x", value: "Allow once"))
  }
}
