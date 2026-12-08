import Foundation
import Testing

@testable import WhelkKit

private final class DiffBox: @unchecked Sendable {
  private let lock = NSLock()
  private var stored: [FileDiff]?
  func store(_ diffs: [FileDiff]) { lock.withLock { stored = diffs } }
  var latest: [FileDiff]? { lock.withLock { stored } }
}

@Suite("OpenCode adapter transport")
struct OpenCodeAdapterTests {

  private let textSession = "ses_07d01700cffePsb9c4WVyZVS3P"

  private func fixtureData(_ name: String) throws -> Data {
    let url = try #require(
      Bundle.module.url(forResource: name, withExtension: "sse", subdirectory: "Fixtures/OpenCode")
    )
    return try Data(contentsOf: url)
  }

  private func makeAdapter(host: String, eventBody: Data) -> OpenCodeAdapter {
    StubURLProtocol.register(
      host: host,
      pathResponses: [
        "/event": [.http(status: 200, body: eventBody)],
        "/session/\(textSession)/message": [.http(status: 200, body: Data("{}".utf8))],
        "/session/\(textSession)/abort": [.http(status: 200, body: Data("{}".utf8))],
        "/session/\(textSession)/permissions/per_1": [.http(status: 200, body: Data("{}".utf8))],
        "/session": [.http(status: 200, body: Data(#"{"id":"ses_new"}"#.utf8))],
      ])
    let configuration = URLSessionConfiguration.ephemeral
    configuration.protocolClasses = [StubURLProtocol.self]
    return OpenCodeAdapter(
      baseURL: URL(string: "http://\(host):4096")!,
      sessionID: textSession,
      urlSession: URLSession(configuration: configuration)
    )
  }

  private func holdEventsUntilThePromptPost(host: String) {
    StubURLProtocol.holdBody(
      host: host, path: "/event", untilRequestTo: "/session/\(textSession)/message")
  }

  private func collect(_ adapter: OpenCodeAdapter, _ request: ChatRequest) async -> [SessionEvent] {
    var events: [SessionEvent] = []
    for await event in adapter.stream(request) {
      events.append(event)
    }
    return events
  }

  @Test("a full turn streams through the transport exactly as the mapper says")
  func fullTurn() async throws {
    let adapter = makeAdapter(
      host: "oc-turn.local", eventBody: try fixtureData("opencode_text_turn"))
    holdEventsUntilThePromptPost(host: "oc-turn.local")
    let request = ChatRequest(
      model: "lm-studio/qwen3-coder-next-mlx",
      messages: [
        ChatMessage(role: .user, content: "Reply with exactly one short sentence about whelks.")
      ]
    )

    let events = await collect(adapter, request)

    guard case .messageStart(let start) = events.first else {
      Issue.record("expected messageStart first, got \(String(describing: events.first))")
      return
    }
    #expect(start.role == .assistant)
    #expect(events.last == .done(Done()))

    #expect(!StubURLProtocol.holdExpired(host: "oc-turn.local"))
    let posts = StubURLProtocol.recordedRequests(host: "oc-turn.local")
      .filter { $0.path.hasSuffix("/message") }
    #expect(posts.count == 1)
    #expect(posts.first?.timeout == OpenCodeAdapter.promptPostTimeout)
    let body = try #require(posts.first?.body)
    let json = try #require(try JSONSerialization.jsonObject(with: body) as? [String: Any])
    let model = try #require(json["model"] as? [String: Any])
    #expect(model["providerID"] as? String == "lm-studio")
    #expect(model["modelID"] as? String == "qwen3-coder-next-mlx")
    let parts = try #require(json["parts"] as? [[String: Any]])
    #expect(
      parts.first?["text"] as? String == "Reply with exactly one short sentence about whelks.")
  }

  @Test("a bus that dies mid-turn terminates with an error, not a hang")
  func deadBus() async throws {
    let full = try fixtureData("opencode_text_turn")
    let text = String(decoding: full, as: UTF8.self)
    let cut = try #require(text.range(of: "session.idle"))
    let truncated = Data(String(text[..<cut.lowerBound]).utf8)

    let adapter = makeAdapter(host: "oc-dead.local", eventBody: truncated)
    let events = await collect(
      adapter,
      ChatRequest(
        model: "lm-studio/qwen3-coder-next-mlx",
        messages: [ChatMessage(role: .user, content: "hi")]
      ))

    #expect(events.contains { if case .error = $0 { true } else { false } })
    guard
      case .messageEnd(let end)? = events.first(where: {
        if case .messageEnd = $0 { true } else { false }
      })
    else {
      Issue.record("expected a synthesized messageEnd")
      return
    }
    #expect(end.stopReason == .error)
    #expect(events.last == .done(Done()))
  }

  @Test("a transport-dead prompt POST fails the turn instead of stranding it")
  func deadPromptPost() async throws {
    let heartbeats = Data(
      String(repeating: "data: {\"type\":\"server.heartbeat\",\"properties\":{}}\n\n", count: 5)
        .utf8)
    StubURLProtocol.register(
      host: "oc-nopost.local",
      pathResponses: [
        "/event": [
          .httpThenDrop(status: 200, partialBody: heartbeats, failure: .networkConnectionLost)
        ],
        "/session/\(textSession)/message": [.failure(.cannotConnectToHost)],
      ])
    let configuration = URLSessionConfiguration.ephemeral
    configuration.protocolClasses = [StubURLProtocol.self]
    let adapter = OpenCodeAdapter(
      baseURL: URL(string: "http://oc-nopost.local:4096")!,
      sessionID: textSession,
      urlSession: URLSession(configuration: configuration)
    )

    let events = await collect(
      adapter,
      ChatRequest(
        model: "", messages: [ChatMessage(role: .user, content: "hi")]
      ))

    #expect(events.contains { if case .error = $0 { true } else { false } })
    #expect(events.last == .done(Done()))
  }

  @Test("a refused answer throws rather than reporting success")
  func respondSurfacesFailure() async throws {
    StubURLProtocol.register(
      host: "oc-perm-fail.local",
      pathResponses: [
        "/event": [.http(status: 200, body: Data())],
        "/session/\(textSession)/permissions/per_1": [.http(status: 503, body: Data("busy".utf8))],
      ])
    let configuration = URLSessionConfiguration.ephemeral
    configuration.protocolClasses = [StubURLProtocol.self]
    let adapter = OpenCodeAdapter(
      baseURL: URL(string: "http://oc-perm-fail.local:4096")!,
      sessionID: textSession,
      urlSession: URLSession(configuration: configuration)
    )

    await #expect(throws: AdapterError.self) {
      try await adapter.respond(
        to: PermissionRequestID("per_1"), selecting: PermissionOptionID("always")
      )
    }
  }

  @Test("respond() posts the option to the permission endpoint verbatim")
  func respondToPermission() async throws {
    let adapter = makeAdapter(host: "oc-perm.local", eventBody: Data())

    try await adapter.respond(
      to: PermissionRequestID("per_1"), selecting: PermissionOptionID("always")
    )

    let posts = StubURLProtocol.recordedRequests(host: "oc-perm.local")
    let post = try #require(posts.first(where: { $0.path.hasSuffix("/permissions/per_1") }))
    let body = try #require(post.body)
    #expect(String(decoding: body, as: UTF8.self) == #"{"response":"always"}"#)
  }

  @Test("session.diff on the bus fires the callback; the log stays diff-free")
  func sessionDiffCallback() async throws {
    let diffSession = "ses_07cad7f2affe7Mkq2C8ja8gsFr"
    StubURLProtocol.register(
      host: "oc-diff.local",
      pathResponses: [
        "/event": [.http(status: 200, body: try fixtureData("opencode_diff_turn"))],
        "/session/\(diffSession)/message": [.http(status: 200, body: Data("{}".utf8))],
      ])
    let configuration = URLSessionConfiguration.ephemeral
    configuration.protocolClasses = [StubURLProtocol.self]
    var adapter = OpenCodeAdapter(
      baseURL: URL(string: "http://oc-diff.local:4096")!,
      sessionID: diffSession,
      urlSession: URLSession(configuration: configuration)
    )
    let box = DiffBox()
    adapter.onSessionDiff = { box.store($0) }

    let events = await collect(
      adapter,
      ChatRequest(
        model: "", messages: [ChatMessage(role: .user, content: "edit the caption")]
      ))

    let diffs = box.latest
    #expect(diffs?.first?.file == "caption.txt")
    #expect(diffs?.first?.additions == 1)
    #expect(
      diffs?.first?.patch.contains("+whelks grow their own shells, and so does this app.") == true)
    #expect(!events.isEmpty)
  }

  @Test("fetchDiff returns the REST truth")
  func fetchDiff() async throws {
    let restBody = Data(
      #"[{"file":"a.swift","patch":"@@ -1 +1 @@\n-x\n+y\n","additions":1,"deletions":1,"status":"modified"}]"#
        .utf8)
    StubURLProtocol.register(
      host: "oc-restdiff.local",
      pathResponses: [
        "/session/\(textSession)/diff": [.http(status: 200, body: restBody)]
      ])
    let configuration = URLSessionConfiguration.ephemeral
    configuration.protocolClasses = [StubURLProtocol.self]
    let adapter = OpenCodeAdapter(
      baseURL: URL(string: "http://oc-restdiff.local:4096")!,
      sessionID: textSession,
      urlSession: URLSession(configuration: configuration)
    )

    let diffs = try await adapter.fetchDiff()

    #expect(diffs.count == 1)
    #expect(diffs.first?.file == "a.swift")
    #expect(diffs.first?.status == "modified")
  }

  @Test("steer posts a message shaped exactly like the prompt POST")
  func steerRequestShape() async throws {
    StubURLProtocol.register(
      host: "oc-steer.local",
      pathResponses: [
        "/session/\(textSession)/message": [.http(status: 200, body: Data("{}".utf8))]
      ])
    let configuration = URLSessionConfiguration.ephemeral
    configuration.protocolClasses = [StubURLProtocol.self]
    let adapter = OpenCodeAdapter(
      baseURL: URL(string: "http://oc-steer.local:4096")!,
      sessionID: textSession,
      urlSession: URLSession(configuration: configuration)
    )

    _ = adapter.steer("make it about whelks", model: "lm-studio/qwen3-coder-next-mlx")

    var posts: [(path: String, body: Data?, timeout: TimeInterval)] = []
    for _ in 0..<PollBudget.turns where posts.isEmpty {
      posts = StubURLProtocol.recordedRequests(host: "oc-steer.local")
      if posts.isEmpty {
        try await Task.sleep(for: PollBudget.step)
      }
    }
    #expect(!posts.isEmpty, PollBudget.timedOut("the steer POST"))
    let body = try #require(posts.first?.body)
    let json = try #require(try JSONSerialization.jsonObject(with: body) as? [String: Any])
    let parts = try #require(json["parts"] as? [[String: Any]])
    #expect(parts.first?["text"] as? String == "make it about whelks")
    let model = try #require(json["model"] as? [String: Any])
    #expect(model["modelID"] as? String == "qwen3-coder-next-mlx")
  }

  @Test("createSession mints and returns the server's session id")
  func createSession() async throws {
    StubURLProtocol.register(
      host: "oc-mint.local",
      pathResponses: [
        "/session": [.http(status: 200, body: Data(#"{"id":"ses_new"}"#.utf8))]
      ])
    let configuration = URLSessionConfiguration.ephemeral
    configuration.protocolClasses = [StubURLProtocol.self]

    let info = try await OpenCodeAdapter.createSession(
      baseURL: URL(string: "http://oc-mint.local:4096")!,
      urlSession: URLSession(configuration: configuration)
    )

    #expect(info.id == "ses_new")
  }

  @Test("createSession sends no Authorization header without a token, Bearer with one")
  func createSessionBearer() async throws {
    StubURLProtocol.register(
      host: "oc-tok-none.local",
      pathResponses: [
        "/session": [.http(status: 200, body: Data(#"{"id":"ses_new"}"#.utf8))]
      ])
    let noneConfig = URLSessionConfiguration.ephemeral
    noneConfig.protocolClasses = [StubURLProtocol.self]
    _ = try await OpenCodeAdapter.createSession(
      baseURL: URL(string: "http://oc-tok-none.local:4096")!,
      urlSession: URLSession(configuration: noneConfig)
    )
    let none = StubURLProtocol.recordedHeaders(host: "oc-tok-none.local")
    #expect(none.first?.headers["Authorization"] == nil)

    StubURLProtocol.register(
      host: "oc-tok-set.local",
      pathResponses: [
        "/session": [.http(status: 200, body: Data(#"{"id":"ses_new"}"#.utf8))]
      ])
    let setConfig = URLSessionConfiguration.ephemeral
    setConfig.protocolClasses = [StubURLProtocol.self]
    _ = try await OpenCodeAdapter.createSession(
      baseURL: URL(string: "http://oc-tok-set.local:4096")!,
      token: "s3cr3t",
      urlSession: URLSession(configuration: setConfig)
    )
    let set = StubURLProtocol.recordedHeaders(host: "oc-tok-set.local")
    #expect(set.first?.headers["Authorization"] == "Bearer s3cr3t")
  }

  @Test("a token authorizes every request the adapter builds")
  func bearerOnEveryRequest() async throws {
    StubURLProtocol.register(
      host: "oc-bearer.local",
      pathResponses: [
        "/event": [.http(status: 200, body: try fixtureData("opencode_text_turn"))],
        "/session/\(textSession)/message": [.http(status: 200, body: Data("{}".utf8))],
      ])
    let configuration = URLSessionConfiguration.ephemeral
    configuration.protocolClasses = [StubURLProtocol.self]
    let adapter = OpenCodeAdapter(
      baseURL: URL(string: "http://oc-bearer.local:4096")!,
      sessionID: textSession,
      token: "s3cr3t",
      urlSession: URLSession(configuration: configuration)
    )
    holdEventsUntilThePromptPost(host: "oc-bearer.local")

    _ = await collect(
      adapter,
      ChatRequest(
        model: "", messages: [ChatMessage(role: .user, content: "hi")]
      ))

    #expect(!StubURLProtocol.holdExpired(host: "oc-bearer.local"))
    let records = StubURLProtocol.recordedHeaders(host: "oc-bearer.local")
    #expect(records.contains { $0.path.hasSuffix("/event") })
    #expect(records.contains { $0.path.hasSuffix("/message") })
    for record in records {
      #expect(record.headers["Authorization"] == "Bearer s3cr3t")
    }
  }
}
