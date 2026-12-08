import Foundation
import Testing

@testable import WhelkKit

@Suite("Whelk Server adapter transport")
struct WhelkHubAdapterTests {

  private let sessionID = "ses_1"

  private func fixtureData(_ name: String) throws -> Data {
    let url = try #require(
      Bundle.module.url(forResource: name, withExtension: "sse", subdirectory: "Fixtures/Hub")
    )
    return try Data(contentsOf: url)
  }

  private func makeAdapter(host: String, eventBody: Data) -> WhelkHubAdapter {
    StubURLProtocol.register(
      host: host,
      pathResponses: [
        "/events": [.http(status: 200, body: eventBody)],
        "/session/\(sessionID)/message": [.http(status: 200, body: Data(#"{"ok":true}"#.utf8))],
        "/session/\(sessionID)/abort": [.http(status: 200, body: Data("{}".utf8))],
        "/session/\(sessionID)/permissions/perm_1": [.http(status: 200, body: Data("{}".utf8))],
        "/session": [.http(status: 200, body: Data(#"{"session_id":"ses_new"}"#.utf8))],
        "/app": [
          .http(
            status: 200, body: Data(#"{"name":"whelk-hub","version":"0.2.0","protocol":1}"#.utf8))
        ],
      ])
    let configuration = URLSessionConfiguration.ephemeral
    configuration.protocolClasses = [StubURLProtocol.self]
    return WhelkHubAdapter(
      baseURL: URL(string: "http://\(host):41235")!,
      sessionID: sessionID,
      token: "dev-token",
      urlSession: URLSession(configuration: configuration)
    )
  }

  private func holdEventsUntilTheMessagePost(host: String) {
    StubURLProtocol.holdBody(
      host: host, path: "/events", untilRequestTo: "/session/\(sessionID)/message")
  }

  private func collect(_ adapter: WhelkHubAdapter, _ request: ChatRequest) async -> [SessionEvent] {
    var events: [SessionEvent] = []
    for await event in adapter.stream(request) { events.append(event) }
    return events
  }

  private func collect(
    _ adapter: WhelkHubAdapter,
    _ request: ChatRequest,
    releasingDropFor host: String
  ) async -> [SessionEvent] {
    var events: [SessionEvent] = []
    for await event in adapter.stream(request) {
      events.append(event)
      if case .messageDelta = event { StubURLProtocol.releaseDrop(host: host) }
    }
    return events
  }

  private func request() -> ChatRequest {
    ChatRequest(
      model: "qwen3-coder", messages: [ChatMessage(role: .user, content: "check the system")])
  }

  @Test("a native-event turn streams straight through — no mapper")
  func fullTurn() async throws {
    let adapter = makeAdapter(host: "d-turn.local", eventBody: try fixtureData("hub_tool_turn"))
    holdEventsUntilTheMessagePost(host: "d-turn.local")
    let events = await collect(adapter, request())

    #expect(events.count == 9)
    guard case .messageStart(let start) = events.first else {
      Issue.record("expected messageStart first, got \(String(describing: events.first))")
      return
    }
    #expect(start.role == .assistant)
    #expect(start.model == "qwen3-coder")
    #expect(
      events.contains {
        if case .permissionRequest(let p) = $0 {
          p.requestID == PermissionRequestID("perm_1")
        } else {
          false
        }
      })
    #expect(
      events.contains { if case .toolCallEnd(let e) = $0 { e.status == .completed } else { false } }
    )
    guard
      case .messageEnd(let end)? = events.first(where: {
        if case .messageEnd = $0 { true } else { false }
      })
    else {
      Issue.record("expected a messageEnd")
      return
    }
    #expect(end.usage?.totalTokens == 52)
    #expect(events.last == .done(Done()))

    #expect(!StubURLProtocol.holdExpired(host: "d-turn.local"))
    let posts = StubURLProtocol.recordedRequests(host: "d-turn.local").filter {
      $0.path.hasSuffix("/message")
    }
    #expect(posts.count == 1)
    #expect(posts.first?.timeout == WhelkHubAdapter.messagePostTimeout)
    let body = try #require(posts.first?.body)
    let json = try #require(try JSONSerialization.jsonObject(with: body) as? [String: Any])
    #expect(json["text"] as? String == "check the system")
  }

  @Test("a stream that dies before done still terminates the log")
  func deadStream() async throws {
    let full = try fixtureData("hub_tool_turn")
    let text = String(decoding: full, as: UTF8.self)
    let cut = try #require(text.range(of: "\"type\":\"message_end\""))
    let truncated = Data(String(text[..<cut.lowerBound]).utf8)

    let adapter = makeAdapter(host: "d-dead.local", eventBody: truncated)
    let events = await collect(adapter, request())

    #expect(events.contains { if case .error = $0 { true } else { false } })
    guard
      case .messageEnd(let end)? = events.last(where: {
        if case .messageEnd = $0 { true } else { false }
      })
    else {
      Issue.record("expected a synthesized messageEnd")
      return
    }
    #expect(end.stopReason == .error)
    #expect(end.messageID == MessageID("msg_1"))
    #expect(events.last == .done(Done()))
  }

  @Test("createSession posts workspace/model and decodes session_id")
  func createSession() async throws {
    _ = makeAdapter(host: "d-create.local", eventBody: Data())
    let config = URLSessionConfiguration.ephemeral
    config.protocolClasses = [StubURLProtocol.self]
    let info = try await WhelkHubAdapter.createSession(
      baseURL: URL(string: "http://d-create.local:41235")!,
      workspace: "~/whelk", modelEndpoint: "http://hub:1234/v1", model: "qwen3-coder",
      token: "dev-token", urlSession: URLSession(configuration: config)
    )
    #expect(info.sessionID == "ses_new")
    let post = try #require(
      StubURLProtocol.recordedRequests(host: "d-create.local").first { $0.path == "/session" })
    let body = try #require(post.body)
    let json = try #require(try JSONSerialization.jsonObject(with: body) as? [String: Any])
    #expect(json["workspace"] as? String == "~/whelk")
    #expect(json["model_endpoint"] as? String == "http://hub:1234/v1")
    #expect(json["model"] as? String == "qwen3-coder")
    let paths = StubURLProtocol.recordedRequests(host: "d-create.local").map(\.path)
    #expect(paths.contains("/app"))
    let app = try #require(paths.firstIndex(of: "/app"))
    let mint = try #require(paths.firstIndex(of: "/session"))
    #expect(app < mint)
  }

  @Test("createSession carries the instructions as system_prompt, and omits a blank one")
  func createSessionCarriesInstructions() async throws {
    let config = URLSessionConfiguration.ephemeral
    config.protocolClasses = [StubURLProtocol.self]
    let cases: [(host: String, prompt: String?, sent: String?)] = [
      (
        "d-prompt.local", "Answer in Rust.\n\nFile notes.md:\nkeep it short",
        "Answer in Rust.\n\nFile notes.md:\nkeep it short"
      ),
      ("d-prompt-blank.local", "  \n", nil),
      ("d-prompt-none.local", nil, nil),
    ]
    for (host, prompt, sent) in cases {
      _ = makeAdapter(host: host, eventBody: Data())
      _ = try await WhelkHubAdapter.createSession(
        baseURL: URL(string: "http://\(host):41235")!,
        workspace: "~/whelk", modelEndpoint: "", model: "qwen3-coder",
        systemPrompt: prompt, token: "dev-token", urlSession: URLSession(configuration: config)
      )
      let post = try #require(
        StubURLProtocol.recordedRequests(host: host).first { $0.path == "/session" })
      let body = try #require(post.body)
      let json = try #require(try JSONSerialization.jsonObject(with: body) as? [String: Any])
      #expect(json["system_prompt"] as? String == sent)
      #expect(json.keys.contains("system_prompt") == (sent != nil))
    }
  }

  @Test("a Work turn's message carries the attached file's text")
  func messageCarriesAttachedText() async throws {
    let adapter = makeAdapter(host: "d-attach.local", eventBody: try fixtureData("hub_tool_turn"))
    holdEventsUntilTheMessagePost(host: "d-attach.local")
    let text = "read this\n\nAttached file \"notes.md\":\nship on Monday"
    _ = await collect(
      adapter,
      ChatRequest(model: "qwen3-coder", messages: [ChatMessage(role: .user, content: text)]))
    #expect(!StubURLProtocol.holdExpired(host: "d-attach.local"))
    let posts = StubURLProtocol.recordedRequests(host: "d-attach.local").filter {
      $0.path.hasSuffix("/message")
    }
    let body = try #require(posts.first?.body)
    let json = try #require(try JSONSerialization.jsonObject(with: body) as? [String: Any])
    #expect(json["text"] as? String == text)
    #expect(json.keys.sorted() == ["text"])
  }

  @Test("a Work turn sends its pictures, and reads when the model took text only")
  func messageCarriesImagesAndReadsTheWithheldAnswer() async throws {
    let host = "d-images.local"
    StubURLProtocol.register(
      host: host,
      pathResponses: [
        "/session/\(sessionID)/message": [
          .http(status: 200, body: Data(#"{"ok":true,"images_withheld":true}"#.utf8))
        ],
        "/session/\(sessionID)/model": [.http(status: 200, body: Data(#"{"ok":true}"#.utf8))],
      ])
    let configuration = URLSessionConfiguration.ephemeral
    configuration.protocolClasses = [StubURLProtocol.self]
    let adapter = WhelkHubAdapter(
      baseURL: URL(string: "http://\(host):41235")!, sessionID: sessionID, token: "dev-token",
      urlSession: URLSession(configuration: configuration))
    let withheld = try await adapter.sendMessage("look", images: ["data:image/png;base64,AAAA"])
    try await adapter.setModel("qwen3-vl")
    #expect(withheld)
    let posts = StubURLProtocol.recordedRequests(host: host)
    let turn = try #require(posts.first { $0.path.hasSuffix("/message") }?.body)
    let sent = try #require(try JSONSerialization.jsonObject(with: turn) as? [String: Any])
    #expect(sent["images"] as? [String] == ["data:image/png;base64,AAAA"])
    let change = try #require(posts.first { $0.path.hasSuffix("/model") }?.body)
    let model = try #require(try JSONSerialization.jsonObject(with: change) as? [String: Any])
    #expect(model["model"] as? String == "qwen3-vl")
  }

  @Test("startLoop posts the prompt, the budget and the cap")
  func startLoopRequest() async throws {
    StubURLProtocol.register(
      host: "d-arm.local",
      pathResponses: ["/session/ses_1/loop": [.http(status: 200, body: Data("{}".utf8))]])
    let config = URLSessionConfiguration.ephemeral
    config.protocolClasses = [StubURLProtocol.self]
    let adapter = WhelkHubAdapter(
      baseURL: URL(string: "http://d-arm.local:41235")!,
      sessionID: "ses_1",
      token: "dev-token",
      urlSession: URLSession(configuration: config)
    )

    try await adapter.startLoop(
      prompt: "keep fixing the failing tests",
      maxIterations: 3,
      doneMarker: nil,
      maxSpendMicros: 0
    )

    let post = try #require(
      StubURLProtocol.recordedRequests(host: "d-arm.local").first {
        $0.path == "/session/ses_1/loop"
      })
    let body = try #require(post.body)
    let json = try #require(try JSONSerialization.jsonObject(with: body) as? [String: Any])
    #expect(json["prompt"] as? String == "keep fixing the failing tests")
    #expect(json["max_iterations"] as? Int == 3)
    #expect(json["max_spend_micros"] as? Int == 0, "zero is an answer, not an omission")
    #expect(json["done_marker"] == nil, "no marker is an absent key, not an empty string")

    let headers = StubURLProtocol.recordedHeaders(host: "d-arm.local")
    #expect(headers.allSatisfy { $0.headers["Authorization"] == "Bearer dev-token" })
  }

  @Test("loopStatus gets the session's loop route, with the server's token")
  func loopStatusRequest() async throws {
    StubURLProtocol.register(
      host: "d-loop.local",
      pathResponses: [
        "/session/ses_1/loop": [
          .http(status: 200, body: Data(#"{"active":true,"spent_micros":1250000}"#.utf8))
        ]
      ])
    let config = URLSessionConfiguration.ephemeral
    config.protocolClasses = [StubURLProtocol.self]
    let adapter = WhelkHubAdapter(
      baseURL: URL(string: "http://d-loop.local:41235")!,
      sessionID: "ses_1",
      token: "dev-token",
      urlSession: URLSession(configuration: config)
    )

    let status = try await adapter.loopStatus()
    #expect(status.spentMicros == 1_250_000)

    let request = try #require(
      StubURLProtocol.recordedRequests(host: "d-loop.local").first {
        $0.path == "/session/ses_1/loop"
      })
    #expect(request.body == nil, "a status read sends no body")
    let headers = StubURLProtocol.recordedHeaders(host: "d-loop.local")
    #expect(headers.allSatisfy { $0.headers["Authorization"] == "Bearer dev-token" })
  }

  @Test("createSession refuses a server whose protocol does not match, before minting")
  func createSessionRefusesMismatch() async throws {
    StubURLProtocol.register(
      host: "d-old.local",
      pathResponses: [
        "/app": [
          .http(
            status: 200, body: Data(#"{"name":"whelk-hub","version":"0.0.9","protocol":99}"#.utf8))
        ],
        "/session": [.http(status: 200, body: Data(#"{"session_id":"ses_new"}"#.utf8))],
      ])
    let config = URLSessionConfiguration.ephemeral
    config.protocolClasses = [StubURLProtocol.self]
    await #expect(throws: AdapterError.self) {
      _ = try await WhelkHubAdapter.createSession(
        baseURL: URL(string: "http://d-old.local:41235")!,
        workspace: "~/whelk", modelEndpoint: "http://hub:1234/v1", model: "qwen3-coder",
        token: "dev-token", urlSession: URLSession(configuration: config)
      )
    }
    let paths = StubURLProtocol.recordedRequests(host: "d-old.local").map(\.path)
    #expect(paths.contains("/app"))
    #expect(!paths.contains("/session"))
  }

  @Test("respond posts the option_id to the permission endpoint")
  func respondPostsOptionID() async throws {
    let adapter = makeAdapter(host: "d-perm.local", eventBody: Data())
    try await adapter.respond(
      to: PermissionRequestID("perm_1"), selecting: PermissionOptionID("once"))
    let post = try #require(
      StubURLProtocol.recordedRequests(host: "d-perm.local").first {
        $0.path.hasSuffix("/permissions/perm_1")
      }
    )
    let body = try #require(post.body)
    let json = try #require(try JSONSerialization.jsonObject(with: body) as? [String: Any])
    #expect(json["option_id"] as? String == "once")
  }

  @Test("the bearer token rides every request")
  func authHeader() async throws {
    let adapter = makeAdapter(host: "d-auth.local", eventBody: try fixtureData("hub_tool_turn"))
    _ = await collect(adapter, request())
    let headers = StubURLProtocol.recordedHeaders(host: "d-auth.local")
    #expect(!headers.isEmpty)
    #expect(headers.allSatisfy { $0.headers["Authorization"] == "Bearer dev-token" })
  }

  private func frame(_ seq: Int, _ json: String) -> Data {
    Data("id: \(seq)\ndata: \(json)\n\n".utf8)
  }
  private let ms = #"{"type":"message_start","message_id":"msg_1","role":"assistant","model":"m"}"#

  @Test("the tail yields each event with the position it arrived at")
  func tailCarriesTheCursor() async throws {
    let end = #"{"type":"message_end","message_id":"msg_1","stop_reason":"natural"}"#
    let host = "d-tail.local"
    StubURLProtocol.register(
      host: host,
      pathResponses: [
        "/events": [.http(status: 200, body: frame(0, ms) + frame(1, end))]
      ])
    let adapter = tailAdapter(host: host)

    var received: [WhelkHubAdapter.Received] = []
    for try await item in adapter.events(sessionID: sessionID) { received.append(item) }

    #expect(received.count == 2)
    #expect(received.first?.seq == 0)
    #expect(received.last?.seq == 1)
  }

  @Test("a cursorless attach asks for the whole log, starting at its first event")
  func tailReplaysFromStart() async throws {
    let host = "d-replay.local"
    StubURLProtocol.register(
      host: host,
      pathResponses: [
        "/events": [.http(status: 200, body: frame(0, ms))]
      ])
    let adapter = tailAdapter(host: host)
    for try await _ in adapter.events(sessionID: sessionID) {}

    #expect(StubURLProtocol.recordedURLs(host: host).contains { $0.contains("since=-1") })
    #expect(WhelkHubAdapter.replayFromStart == -1)
  }

  @Test("a dropped tail throws rather than yielding a failure into the record")
  func tailThrowsOnDrop() async throws {
    let host = "d-tail-drop.local"
    StubURLProtocol.register(
      host: host,
      pathResponses: [
        "/events": [
          .httpThenDrop(status: 200, partialBody: frame(0, ms), failure: .networkConnectionLost)
        ]
      ])
    let adapter = tailAdapter(host: host)

    var yielded: [SessionEvent] = []
    var threw = false
    do {
      for try await item in adapter.events(sessionID: sessionID) { yielded.append(item.event) }
    } catch { threw = true }

    #expect(threw)
    #expect(!yielded.contains { if case .error = $0 { return true } else { return false } })
  }

  @Test("an unreadable frame is surfaced, not skipped")
  func tailSurfacesADecodeFailure() async throws {
    let host = "d-garbage.local"
    StubURLProtocol.register(
      host: host,
      pathResponses: [
        "/events": [.http(status: 200, body: Data("id: 0\ndata: {\"type\":\n\n".utf8))]
      ])
    let adapter = tailAdapter(host: host)

    var events: [SessionEvent] = []
    for try await item in adapter.events(sessionID: sessionID) { events.append(item.event) }

    #expect(
      events.contains {
        if case .error(let e) = $0 { return e.code == .decode } else { return false }
      })
  }

  @Test("the raw frame handed to the tail keeps a field the native event never models")
  func rawFrameOutlivesTheNativeModel() throws {
    let frame =
      #"{"type":"message_delta","message_id":"m1","channel":"text","text":"hi","provenance":"server-x"}"#
    let received = WhelkHubAdapter.received(fromFrame: frame, seq: 7)

    #expect(received.seq == 7)
    #expect(
      received.raw == frame,
      "the tail is handed the verbatim wire frame, so a field the native SessionEvent does not declare still reaches whelk_core::session_tail verbatim, instead of being flattened through the native type at the adapter"
    )
    #expect(received.raw.contains("provenance"))

    let reencoded = try String(decoding: JSONEncoder().encode(received.event), as: UTF8.self)
    #expect(
      !reencoded.contains("provenance"),
      "re-encoding the decoded native event is the RD-1067 loss: the field the native type does not model is gone, which is why the raw frame is handed through instead"
    )
  }

  @Test("an undecodable frame still yields a decodable error the tail can record")
  func undecodableFrameCarriesARecordableError() throws {
    let received = WhelkHubAdapter.received(fromFrame: "{\"type\":", seq: 3)

    if case .error(let error) = received.event {
      #expect(error.code == .decode)
    } else {
      Issue.record("expected a decode error, got \(received.event)")
    }
    _ = try JSONDecoder().decode(SessionEvent.self, from: Data(received.raw.utf8))
  }

  @Test("sending a turn posts it and nothing more")
  func sendPostsOnly() async throws {
    let host = "d-send.local"
    StubURLProtocol.register(
      host: host,
      pathResponses: [
        "/session/\(sessionID)/message": [.http(status: 200, body: Data(#"{"ok":true}"#.utf8))]
      ])
    let adapter = tailAdapter(host: host)

    try await adapter.sendMessage("do the thing")

    let paths = StubURLProtocol.recordedRequests(host: host).map(\.path)
    #expect(paths == ["/session/\(sessionID)/message"])
  }

  @Test("stopping a turn tells the server, because that is where the work is")
  func abortPostsToTheHub() async throws {
    let host = "d-abort.local"
    StubURLProtocol.register(
      host: host,
      pathResponses: [
        "/session/\(sessionID)/abort": [.http(status: 200, body: Data("{}".utf8))]
      ])
    let adapter = tailAdapter(host: host)

    try await adapter.abort()

    #expect(
      StubURLProtocol.recordedRequests(host: host).map(\.path) == ["/session/\(sessionID)/abort"])
  }

  private func tailAdapter(host: String) -> WhelkHubAdapter {
    let config = URLSessionConfiguration.ephemeral
    config.protocolClasses = [StubURLProtocol.self]
    return WhelkHubAdapter(
      baseURL: URL(string: "http://\(host):41235")!, sessionID: sessionID, token: "dev-token",
      urlSession: URLSession(configuration: config)
    )
  }

  @Test("a mid-turn stream drop reconnects from the cursor and completes silently")
  func reconnectResumes() async throws {
    let d1 = #"{"type":"message_delta","message_id":"msg_1","channel":"text","text":"Hel"}"#
    let d2 = #"{"type":"message_delta","message_id":"msg_1","channel":"text","text":"lo "}"#
    let d3 = #"{"type":"message_delta","message_id":"msg_1","channel":"text","text":"there"}"#
    let end = #"{"type":"message_end","message_id":"msg_1","stop_reason":"natural"}"#
    let done = #"{"type":"done"}"#
    let first = frame(0, ms) + frame(1, d1) + frame(2, d2)
    let second = frame(3, d3) + frame(4, end) + frame(5, done)
    let host = "d-reconnect.local"
    StubURLProtocol.register(
      host: host,
      pathResponses: [
        "/events": [
          .httpThenDrop(status: 200, partialBody: first, failure: .networkConnectionLost),
          .http(status: 200, body: second),
        ],
        "/session/\(sessionID)/message": [.http(status: 200, body: Data(#"{"ok":true}"#.utf8))],
        "/session/\(sessionID)/abort": [.http(status: 200, body: Data("{}".utf8))],
      ])
    let config = URLSessionConfiguration.ephemeral
    config.protocolClasses = [StubURLProtocol.self]
    let adapter = WhelkHubAdapter(
      baseURL: URL(string: "http://\(host):41235")!, sessionID: sessionID, token: "dev-token",
      urlSession: URLSession(configuration: config)
    )

    StubURLProtocol.gateDrop(host: host)

    let events = await collect(adapter, request(), releasingDropFor: host)

    #expect(!StubURLProtocol.dropGateExpired(host: host))
    #expect(events.last == .done(Done()))
    #expect(!events.contains { if case .error = $0 { true } else { false } })
    let text = events.compactMap { if case .messageDelta(let d) = $0 { d.text } else { nil } }
      .joined()
    #expect(text == "Hello there")
    #expect(StubURLProtocol.recordedRequests(host: host).filter { $0.path == "/events" }.count == 2)
  }

  @Test("repeated drops exhaust the reconnect budget and terminate the log")
  func reconnectExhausts() async throws {
    let host = "d-exhaust.local"
    StubURLProtocol.register(
      host: host,
      pathResponses: [
        "/events": [
          .httpThenDrop(status: 200, partialBody: frame(0, ms), failure: .networkConnectionLost)
        ],
        "/session/\(sessionID)/message": [.http(status: 200, body: Data(#"{"ok":true}"#.utf8))],
        "/session/\(sessionID)/abort": [.http(status: 200, body: Data("{}".utf8))],
      ])
    let config = URLSessionConfiguration.ephemeral
    config.protocolClasses = [StubURLProtocol.self]
    let adapter = WhelkHubAdapter(
      baseURL: URL(string: "http://\(host):41235")!, sessionID: sessionID, token: "dev-token",
      urlSession: URLSession(configuration: config)
    )

    let events = await collect(adapter, request())

    #expect(events.contains { if case .error = $0 { true } else { false } })
    #expect(events.last == .done(Done()))
    #expect(StubURLProtocol.recordedRequests(host: host).filter { $0.path == "/events" }.count == 4)
  }
}

private struct Unreadable: Error {}

private func decoded<T>(_ data: Data, _ decode: (String) -> T?) throws -> T {
  guard let value = decode(String(decoding: data, as: UTF8.self)) else { throw Unreadable() }
  return value
}

private func decodedVitals(_ data: Data) throws -> HubVitals {
  try decoded(data) { hubVitals(body: $0) }
}
private func decodedDigest(_ data: Data) throws -> HubDigest {
  try decoded(data) { hubDigest(body: $0) }
}
private func decodedBrought(_ data: Data) throws -> HubBrought {
  try decoded(data) { hubBrought(body: $0) }
}
private func decodedSessions(_ data: Data) throws -> [HubSessionSummary] {
  try decoded(data) { hubSessions(body: $0) }
}

@Suite("Hub vitals")
struct HubVitalsTests {

  @Test("a partial reading decodes, because most fields are platform-dependent")
  func partialReading() throws {
    let json = Data(#"{"load":[2.0,1.5,1.2],"cores":8,"sessions":3,"loops":1}"#.utf8)
    let vitals = try decodedVitals(json)
    #expect(vitals.thermalPressure == nil)
    #expect(vitals.sessions == 3)
    #expect(vitals.loops == 1)
  }

  @Test("load is reported per core, which is the form that compares")
  func loadPerCore() throws {
    let json = Data(#"{"load":[8.0,7.0,6.0],"cores":16,"sessions":0,"loops":0}"#.utf8)
    let vitals = try decodedVitals(json)
    #expect(vitals.loadPerCore == 0.5)
  }

  @Test("memory needs both halves before it means anything")
  func memoryFraction() throws {
    let known = Data(#"{"memory_total":100,"memory_free":25,"sessions":0,"loops":0}"#.utf8)
    #expect(try decodedVitals(known).memoryUsedFraction == 0.75)

    let partial = Data(#"{"memory_total":100,"sessions":0,"loops":0}"#.utf8)
    #expect(try decodedVitals(partial).memoryUsedFraction == nil)
  }

  @Test("a server with no readable sources still answers its own counts")
  func countsAlwaysPresent() throws {
    let json = Data(#"{"sessions":2,"loops":0}"#.utf8)
    let vitals = try decodedVitals(json)
    #expect(vitals.sessions == 2)
    #expect(vitals.load == nil)
    #expect(vitals.loadPerCore == nil)
  }
}

@Suite("Hub sessions list")
struct HubSessionsListTests {

  @Test("a session summary decodes, including an absent interval")
  func decode() throws {
    let json = Data(
      #"{"sessions":[{"session_id":"ses_2","workspace":"~/proj","model":"qwen","looping":false,"loop_remaining":0,"loop_total":0,"scheduled":false,"awaiting_you":true,"turns":3},{"session_id":"ses_1","workspace":"~","model":"llama","looping":true,"loop_remaining":2,"loop_total":5,"scheduled":true,"interval_secs":3600,"awaiting_you":false,"turns":7}]}"#
        .utf8)
    let sessions = try decodedSessions(json)
    #expect(sessions.count == 2)
    #expect(sessions[0].sessionId == "ses_2")
    #expect(sessions[0].awaitingYou)
    #expect(sessions[0].intervalSecs == nil)
    #expect(sessions[1].intervalSecs == 3600)
    #expect(sessions[1].loopTotal == 5)
  }

  @Test("a row missing scalar fields decodes with defaults rather than emptying the list")
  func tolerant() throws {
    let json = Data(#"{"sessions":[{"session_id":"ses_x"}]}"#.utf8)
    let session = try #require(try decodedSessions(json).first)
    #expect(session.sessionId == "ses_x")
    #expect(session.workspace == "")
    #expect(session.turns == 0)
    #expect(!session.looping)
    #expect(session.intervalSecs == nil)
  }

  @Test("listSessions reads the array over the wire")
  func transport() async throws {
    let host = "d-sessions.local"
    StubURLProtocol.register(
      host: host,
      pathResponses: [
        "/sessions": [
          .http(
            status: 200,
            body: Data(
              #"{"sessions":[{"session_id":"ses_9","workspace":"~/w","model":"m","looping":false,"loop_remaining":0,"loop_total":0,"scheduled":false,"awaiting_you":false,"turns":1}]}"#
                .utf8))
        ]
      ])
    let configuration = URLSessionConfiguration.ephemeral
    configuration.protocolClasses = [StubURLProtocol.self]
    let sessions = try await WhelkHubAdapter.listSessions(
      baseURL: URL(string: "http://\(host):41235")!,
      token: "dev-token",
      urlSession: URLSession(configuration: configuration)
    )
    #expect(sessions.count == 1)
    #expect(sessions.first?.sessionId == "ses_9")
  }
}

@Suite("Hub digest")
struct HubDigestTests {

  @Test("a session that measured nothing still decodes")
  func minimal() throws {
    let json = Data(
      #"{"sessions":[{"session_id":"ses_1","workspace":"~/w","turns":0,"tools_run":0,"tools_failed":0,"awaiting_you":false,"errors":0}],"quiet":1,"awaiting_you":0}"#
        .utf8)
    let digest = try decodedDigest(json)
    #expect(digest.sessions.first?.lastWord == nil)
    #expect(digest.quiet == 1)
    #expect(!digest.isEmpty)
  }

  @Test("trouble counts failed tools as well as errors")
  func trouble() throws {
    let json = Data(
      #"{"sessions":[{"session_id":"a","workspace":"~/w","turns":3,"tools_run":9,"tools_failed":2,"awaiting_you":false,"errors":0}],"quiet":0,"awaiting_you":0}"#
        .utf8)
    let session = try #require(try decodedDigest(json).sessions.first)
    #expect(session.hadTrouble)
  }

  @Test("a brought remote server decodes with the host it is bound to")
  func broughtRemote() throws {
    let json = Data(
      #"{"gateway_enabled":true,"brought":[{"id":"acme","transport":"remote","reaches":"mcp.acme.example","verified":false}]}"#
        .utf8)
    let reply = try decodedBrought(json)
    #expect(reply.gatewayEnabled)
    let server = try #require(reply.brought.first)
    #expect(server.id == "acme")
    #expect(server.transport == "remote")
    #expect(server.reaches == "mcp.acme.example")
    #expect(server.program == nil)
    #expect(!server.verified)
  }

  @Test("a brought stdio server names a program and no host")
  func broughtStdio() throws {
    let json = Data(
      #"{"gateway_enabled":false,"brought":[{"id":"notes","transport":"stdio","reaches":null,"program":"npx","verified":false}]}"#
        .utf8)
    let reply = try decodedBrought(json)
    #expect(!reply.gatewayEnabled)
    let server = try #require(reply.brought.first)
    #expect(server.transport == "stdio")
    #expect(server.reaches == nil)
    #expect(server.program == "npx")
  }

  @Test("a brought server carries its data boundary, and an older server has none")
  func broughtBoundary() throws {
    let json = Data(
      #"{"gateway_enabled":true,"brought":[{"id":"notes","transport":"stdio","program":"notes-mcp","boundary":"local"},{"id":"acme","transport":"remote","reaches":"mcp.acme.example","boundary":"cloud"}]}"#
        .utf8)
    let reply = try decodedBrought(json)
    #expect(reply.brought[0].boundary == "local")
    #expect(reply.brought[1].boundary == "cloud")
    let older = try decodedBrought(
      Data(#"{"brought":[{"id":"acme","transport":"remote","reaches":"h"}]}"#.utf8))
    #expect(older.brought[0].boundary == nil)
  }

  @Test("an unknown transport decodes rather than failing the list")
  func broughtUnknownTransport() throws {
    let json = Data(
      #"{"gateway_enabled":true,"brought":[{"id":"future","transport":"carrier-pigeon","reaches":null,"verified":false},{"id":"acme","transport":"remote","reaches":"mcp.acme.example","verified":false}]}"#
        .utf8)
    let reply = try decodedBrought(json)
    #expect(reply.brought.count == 2)
    #expect(reply.brought[0].transport == "unknown")
    #expect(reply.brought[1].transport == "remote")
  }

  @Test("a refused brought server carries its reason")
  func broughtRefused() throws {
    let json = Data(
      #"{"gateway_enabled":true,"brought":[{"id":"github","transport":"remote","reaches":"mcp.example","verified":false,"served":false,"refusal":"that id is a built-in connector. Rename it in WHELK_MCP_SERVERS."}]}"#
        .utf8)
    let reply = try decodedBrought(json)
    let server = try #require(reply.brought.first)
    #expect(!server.served)
    #expect(server.refusal?.contains("WHELK_MCP_SERVERS") == true)
  }

  @Test("an older server's entries decode as served")
  func broughtOlderHub() throws {
    let json = Data(
      #"{"gateway_enabled":true,"brought":[{"id":"acme","transport":"remote","reaches":"mcp.acme.example","verified":false}]}"#
        .utf8)
    let reply = try decodedBrought(json)
    let server = try #require(reply.brought.first)
    #expect(server.served)
    #expect(server.refusal == nil)
  }

  @Test("two entries may share an id and both decode")
  func broughtDuplicateIDs() throws {
    let json = Data(
      #"{"gateway_enabled":true,"brought":[{"id":"notes","transport":"remote","reaches":"a.example","verified":false,"served":true},{"id":"notes","transport":"stdio","reaches":null,"program":"npx","verified":false,"served":false,"refusal":"that id is already serving on this gateway, so this entry would never start. Rename it in WHELK_MCP_STDIO_SERVERS."}]}"#
        .utf8)
    let reply = try decodedBrought(json)
    #expect(reply.brought.count == 2)
    #expect(reply.brought.map { $0.id } == ["notes", "notes"])
    #expect(reply.brought.map { $0.served } == [true, false])
  }

  @Test("nothing running is distinct from everything being quiet")
  func emptyVersusQuiet() throws {
    let none = Data(#"{"sessions":[],"quiet":0,"awaiting_you":0}"#.utf8)
    #expect(try decodedDigest(none).isEmpty)
    let quiet = Data(
      #"{"sessions":[{"session_id":"a","workspace":"~/w","turns":2,"tools_run":4,"tools_failed":0,"awaiting_you":false,"errors":0}],"quiet":1,"awaiting_you":0}"#
        .utf8)
    #expect(!(try decodedDigest(quiet).isEmpty))
  }

  @Test("a member token gets nil from vitals and digest, not a thrown 401")
  func operatorOnlyEndpointsDegradeOn401() async throws {
    func adapter(host: String, path: String) -> WhelkHubAdapter {
      StubURLProtocol.register(
        host: host, pathResponses: [path: [.http(status: 401, body: Data("unauthorized".utf8))]])
      let config = URLSessionConfiguration.ephemeral
      config.protocolClasses = [StubURLProtocol.self]
      return WhelkHubAdapter(
        baseURL: URL(string: "http://\(host):41235")!,
        sessionID: "ses_1",
        token: "member-token",
        urlSession: URLSession(configuration: config)
      )
    }
    #expect(try await adapter(host: "d-vitals-401.local", path: "/vitals").vitals() == nil)
    #expect(try await adapter(host: "d-digest-401.local", path: "/digest").digest() == nil)
  }

  @Test("modelGap returns the notice when the app body carries model_gap")
  func modelGapReadsTheNotice() async throws {
    let host = "d-model-gap.local"
    StubURLProtocol.register(
      host: host,
      pathResponses: [
        "/app": [
          .http(
            status: 200,
            body: Data(
              #"{"name":"whelk-hub","protocol":1,"model_gap":"no model is certified for this tier."}"#
                .utf8))
        ]
      ])
    let config = URLSessionConfiguration.ephemeral
    config.protocolClasses = [StubURLProtocol.self]
    let notice = await WhelkHubAdapter.modelGap(
      baseURL: URL(string: "http://\(host):41235")!,
      token: "dev-token",
      urlSession: URLSession(configuration: config))
    #expect(notice == "no model is certified for this tier.")
  }

  @Test("modelGap returns nil when the app body carries no model_gap")
  func modelGapIsNilWithoutTheField() async throws {
    let host = "d-no-model-gap.local"
    StubURLProtocol.register(
      host: host,
      pathResponses: [
        "/app": [.http(status: 200, body: Data(#"{"name":"whelk-hub","protocol":1}"#.utf8))]
      ])
    let config = URLSessionConfiguration.ephemeral
    config.protocolClasses = [StubURLProtocol.self]
    let notice = await WhelkHubAdapter.modelGap(
      baseURL: URL(string: "http://\(host):41235")!,
      token: "dev-token",
      urlSession: URLSession(configuration: config))
    #expect(notice == nil)
  }
}
