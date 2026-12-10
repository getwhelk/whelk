import Foundation
import Testing

@testable import WhelkKit

@Suite("Hub member retry")
struct HubMemberRetryTests {
  private func session() -> URLSession {
    let config = URLSessionConfiguration.ephemeral
    config.protocolClasses = [StubURLProtocol.self]
    return URLSession(configuration: config)
  }

  private func bearer(_ host: String, path: String, nth: Int) -> String? {
    let seen = StubURLProtocol.recordedHeaders(host: host).filter { $0.path == path }
    guard seen.indices.contains(nth) else { return nil }
    return seen[nth].headers["Authorization"]
  }

  @Test func theEventStreamFallsBackToTheMemberToken() async throws {
    let host = "d-stream-retry.local"
    StubURLProtocol.register(
      host: host,
      pathResponses: [
        "/events": [
          .http(status: 403, body: Data()),
          .http(status: 200, body: Data("data: {}\n\n".utf8)),
        ]
      ])
    let base = URL(string: "http://\(host):41235")!
    _ = try await WhelkHubAdapter.openStream(
      hubEventsCall(sessionId: "ses_1", since: nil), baseURL: base, token: "lease",
      member: "member", urlSession: WhelkURLSession(session()))
    #expect(bearer(host, path: "/events", nth: 0) == "Bearer lease")
    #expect(bearer(host, path: "/events", nth: 1) == "Bearer member")
  }

  @Test func anUnarmedConversationSetsTheAccessGrantWithNoSession() async throws {
    let host = "d-access-unarmed.local"
    StubURLProtocol.register(
      host: host,
      pathResponses: [
        "/connectors/github/access": [
          .http(status: 200, body: Data(#"{"id":"github","access":"read"}"#.utf8))
        ]
      ])
    let base = URL(string: "http://\(host):41235")!
    try await WhelkHubAdapter.setConnectorAccess(
      baseURL: base, token: "lease", member: "member", urlSession: session(),
      connector: "github", access: "read")
    #expect(bearer(host, path: "/connectors/github/access", nth: 0) == "Bearer lease")
  }

  @Test func theEventStreamNamesASkewWhenBothCredentialsAreRefused() async throws {
    let host = "d-stream-skew.local"
    let ahead = WhelkHubAdapter.expectedProtocol + 1
    StubURLProtocol.register(
      host: host,
      pathResponses: [
        "/events": [.http(status: 403, body: Data()), .http(status: 403, body: Data())],
        "/app": [
          .http(
            status: 200,
            body: Data(#"{"name":"whelk-hub","version":"9.9.9","protocol":\#(ahead)}"#.utf8))
        ],
      ])
    let base = URL(string: "http://\(host):41235")!
    let error = await #expect(throws: AdapterError.self) {
      _ = try await WhelkHubAdapter.openStream(
        hubEventsCall(sessionId: "ses_1", since: nil), baseURL: base, token: "lease",
        member: "member", urlSession: WhelkURLSession(session()))
    }
    #expect(
      try #require(error)
        == .protocolMismatch(
          address: "\(host):41235", hub: ahead, client: WhelkHubAdapter.expectedProtocol))
    #expect(bearer(host, path: "/app", nth: 0) == "Bearer member")
  }

  private func sentMessageID(_ host: String) throws -> String? {
    let body = try #require(
      StubURLProtocol.recordedRequests(host: host).first { $0.path == "/session/ses_1/message" }?
        .body)
    let object = try JSONSerialization.jsonObject(with: body) as? [String: Any]
    return object?["message_id"] as? String
  }

  @Test func aTurnNamesItsPromptWithTheLocalMessageID() async throws {
    let host = "d-prompt-id.local"
    StubURLProtocol.register(
      host: host,
      pathResponses: ["/session/ses_1/message": [.http(status: 200, body: Data())]])
    let adapter = WhelkHubAdapter(
      baseURL: URL(string: "http://\(host):41235")!,
      sessionID: "ses_1", token: "lease", member: nil, urlSession: session())
    try await adapter.sendMessage("fix it", messageID: "m-local-1")
    #expect(try sentMessageID(host) == "m-local-1")
  }

  @Test func aFollowUpNamesItsPromptWithItsQueueID() async throws {
    let host = "d-follow-up-id.local"
    StubURLProtocol.register(
      host: host,
      pathResponses: ["/session/ses_1/message": [.http(status: 200, body: Data())]])
    let adapter = WhelkHubAdapter(
      baseURL: URL(string: "http://\(host):41235")!,
      sessionID: "ses_1", token: "lease", member: nil, urlSession: session())
    try await adapter.sendFollowUp("and then", queueID: QueueID(rawValue: "q-9"))
    #expect(try sentMessageID(host) == "q-9")
  }

  @Test func aStaleLeaseFallsBackToTheMemberToken() async throws {
    let host = "d-retry-ok.local"
    StubURLProtocol.register(
      host: host,
      pathResponses: [
        "/session/ses_1/message": [
          .http(status: 403, body: Data("stale lease".utf8)),
          .http(status: 200, body: Data()),
        ]
      ])
    let adapter = WhelkHubAdapter(
      baseURL: URL(string: "http://\(host):41235")!,
      sessionID: "ses_1", token: "lease", member: "member",
      urlSession: session()
    )
    try await adapter.sendMessage("hi")
    #expect(bearer(host, path: "/session/ses_1/message", nth: 0) == "Bearer lease")
    #expect(bearer(host, path: "/session/ses_1/message", nth: 1) == "Bearer member")
    let appHits = StubURLProtocol.recordedRequests(host: host).filter { $0.path == "/app" }
    #expect(appHits.isEmpty, "a successful retry must not probe the handshake")
  }

  @Test func aServerRefusingBothCredentialsIsNamedAsASkewNotAccess() async throws {
    let host = "d-retry-skew.local"
    let ahead = WhelkHubAdapter.expectedProtocol + 1
    StubURLProtocol.register(
      host: host,
      pathResponses: [
        "/session/ses_1/message": [
          .http(status: 403, body: Data()),
          .http(status: 403, body: Data()),
        ],
        "/app": [
          .http(
            status: 200,
            body: Data(#"{"name":"whelk-hub","version":"9.9.9","protocol":\#(ahead)}"#.utf8))
        ],
      ])
    let adapter = WhelkHubAdapter(
      baseURL: URL(string: "http://\(host):41235")!,
      sessionID: "ses_1", token: "lease", member: "member",
      urlSession: session()
    )
    let error = await #expect(throws: AdapterError.self) {
      try await adapter.sendMessage("hi")
    }
    #expect(
      try #require(error)
        == .protocolMismatch(
          address: "\(host):41235", hub: ahead, client: WhelkHubAdapter.expectedProtocol))
    let writes = StubURLProtocol.recordedRequests(host: host).filter {
      $0.path == "/session/ses_1/message"
    }
    #expect(writes.count == 2, "both the lease and the member are tried before naming the skew")
    #expect(
      bearer(host, path: "/app", nth: 0) == "Bearer member",
      "the skew probe authenticates /app with the member token, not the refused lease"
    )
  }

  @Test func aRefusalOnACompatibleServerStaysAnAuthFailure() async throws {
    let host = "d-retry-auth.local"
    let current = WhelkHubAdapter.expectedProtocol
    StubURLProtocol.register(
      host: host,
      pathResponses: [
        "/session/ses_1/message": [
          .http(status: 403, body: Data()),
          .http(status: 403, body: Data()),
        ],
        "/app": [
          .http(
            status: 200,
            body: Data(#"{"name":"whelk-hub","version":"0.2.0","protocol":\#(current)}"#.utf8))
        ],
      ])
    let adapter = WhelkHubAdapter(
      baseURL: URL(string: "http://\(host):41235")!,
      sessionID: "ses_1", token: "lease", member: "member",
      urlSession: session()
    )
    let error = await #expect(throws: AdapterError.self) {
      try await adapter.sendMessage("hi")
    }
    guard case .http(status: 403, _) = try #require(error) else {
      Issue.record("a refusal on a compatible server must stay an HTTP 403, not a version refusal")
      return
    }
  }

  @Test func aMentionLookupNeverProbesForSkew() async throws {
    let host = "d-mention-noskew.local"
    let current = WhelkHubAdapter.expectedProtocol
    StubURLProtocol.register(
      host: host,
      pathResponses: [
        "/session/ses_1/mentions": [
          .http(status: 403, body: Data()), .http(status: 403, body: Data()),
        ],
        "/app": [
          .http(
            status: 200,
            body: Data(#"{"name":"whelk-hub","version":"9.9.9","protocol":\#(current)}"#.utf8))
        ],
      ])
    let adapter = WhelkHubAdapter(
      baseURL: URL(string: "http://\(host):41235")!,
      sessionID: "ses_1", token: "lease", member: "member", urlSession: session()
    )
    _ = try? await adapter.mentionCandidates(prefix: "READ")
    let appHits = StubURLProtocol.recordedRequests(host: host).filter { $0.path == "/app" }
    #expect(appHits.isEmpty, "a mention lookup must not open the skew probe on the draw loop")
  }

  // The mention call's 5-second draw-loop bound is shorter than a stall on a
  // loaded CI simulator, so the retry is checked on the same call with no bound.
  @Test func aMentionCallRetriesTheMemberWithoutTheSkewProbe() async throws {
    let host = "d-mention-retry.local"
    StubURLProtocol.register(
      host: host,
      pathResponses: [
        "/session/ses_1/mentions": [
          .http(status: 403, body: Data()), .http(status: 403, body: Data()),
        ]
      ])
    var call = hubMentionsCall(sessionId: "ses_1", prefix: "READ")
    call.timeoutSeconds = 0
    await #expect(throws: AdapterError.self) {
      _ = try await WhelkHubAdapter.send(
        call, baseURL: URL(string: "http://\(host):41235")!, token: "lease",
        member: "member", urlSession: WhelkURLSession(session()), probeSkew: false)
    }
    #expect(bearer(host, path: "/session/ses_1/mentions", nth: 0) == "Bearer lease")
    #expect(bearer(host, path: "/session/ses_1/mentions", nth: 1) == "Bearer member")
  }

  @Test func a403IsASeatRefusalAndA401IsABadToken() async throws {
    let current = WhelkHubAdapter.expectedProtocol
    let app = [
      "/app": [
        StubURLProtocol.StubResponse.http(
          status: 200,
          body: Data(#"{"name":"whelk-hub","version":"0.2.0","protocol":\#(current)}"#.utf8))
      ]
    ]
    let body = Data(#"{"error":"This conversation needs a seat."}"#.utf8)

    let seatHost = "d-split-403.local"
    StubURLProtocol.register(
      host: seatHost,
      pathResponses: ["/session/ses_1/message": [.http(status: 403, body: body)]].merging(app) {
        a, _ in a
      })
    let seat = await #expect(throws: AdapterError.self) {
      try await WhelkHubAdapter(
        baseURL: URL(string: "http://\(seatHost):41235")!,
        sessionID: "ses_1", token: "member", member: "member", urlSession: session()
      ).sendMessage("hi")
    }
    #expect(try #require(seat) == .serverRefused(said: "This conversation needs a seat."))

    let badHost = "d-split-401.local"
    StubURLProtocol.register(
      host: badHost,
      pathResponses: ["/session/ses_1/message": [.http(status: 401, body: body)]].merging(app) {
        a, _ in a
      })
    let bad = await #expect(throws: AdapterError.self) {
      try await WhelkHubAdapter(
        baseURL: URL(string: "http://\(badHost):41235")!,
        sessionID: "ses_1", token: "member", member: "member", urlSession: session()
      ).sendMessage("hi")
    }
    #expect(
      try #require(bad)
        == .http(status: 401, serverMessage: #"{"error":"This conversation needs a seat."}"#))

    let bareHost = "d-split-401-bare.local"
    StubURLProtocol.register(
      host: bareHost,
      pathResponses: [
        "/session/ses_1/message": [
          .http(status: 401, body: Data(#"{"error":"unauthorized"}"#.utf8))
        ]
      ].merging(app) { a, _ in a })
    let bare = await #expect(throws: AdapterError.self) {
      try await WhelkHubAdapter(
        baseURL: URL(string: "http://\(bareHost):41235")!,
        sessionID: "ses_1", token: "member", member: "member", urlSession: session()
      ).sendMessage("hi")
    }
    #expect(try #require(bare) == .http(status: 401, serverMessage: #"{"error":"unauthorized"}"#))
  }

  @Test func withoutASecondCredentialTheMemberIsNotResent() async throws {
    let host = "d-retry-single.local"
    StubURLProtocol.register(
      host: host,
      pathResponses: [
        "/session/ses_1/message": [.http(status: 403, body: Data())],
        "/app": [
          .http(
            status: 200,
            body: Data(#"{"name":"whelk-hub","version":"0.2.0","protocol":1}"#.utf8))
        ],
      ])
    let adapter = WhelkHubAdapter(
      baseURL: URL(string: "http://\(host):41235")!,
      sessionID: "ses_1", token: "member", member: "member",
      urlSession: session()
    )
    await #expect(throws: AdapterError.self) {
      try await adapter.sendMessage("hi")
    }
    let writes = StubURLProtocol.recordedRequests(host: host).filter {
      $0.path == "/session/ses_1/message"
    }
    #expect(writes.count == 1, "one credential means one attempt, never a duplicate send")
  }
}
