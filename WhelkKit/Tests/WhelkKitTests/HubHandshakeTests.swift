import Foundation
import Testing

@testable import WhelkKit

@Suite("Hub handshake")
struct HubHandshakeTests {
  @Test func expectedProtocolMatchesTheSharedFixture() throws {
    let url = try #require(
      Bundle.module.url(
        forResource: "protocol", withExtension: "json", subdirectory: "Fixtures/wire"),
      "missing shared protocol fixture"
    )
    let object =
      try JSONSerialization.jsonObject(
        with: try Data(contentsOf: url)
      ) as? [String: Any]
    let pinned = try #require(object?["protocol"] as? Int, "fixture has no protocol number")
    #expect(WhelkHubAdapter.expectedProtocol == pinned)
  }

  @Test func seatRetryDecisionMatchesTheSharedFixture() throws {
    let url = try #require(
      Bundle.module.url(
        forResource: "seat-retry", withExtension: "json", subdirectory: "Fixtures/wire"),
      "missing shared seat-retry fixture"
    )
    let root =
      try JSONSerialization.jsonObject(with: try Data(contentsOf: url)) as? [String: Any]
    let cases = try #require(root?["cases"] as? [[String: Any]], "fixture has no cases")
    #expect(cases.count == 11, "seat-retry fixture case count drifted")
    for row in cases {
      let name = row["name"] as? String ?? "?"
      let status = try #require(row["status"] as? Int, "case \(name) has no status")
      let lease = row["lease"] as? String
      let member = row["member"] as? String
      let isRefusal = try #require(row["is_refusal"] as? Bool, "case \(name) has no is_refusal")
      let hasOther = try #require(row["has_other"] as? Bool, "case \(name) has no has_other")
      #expect(
        WhelkHubAdapter.isRefusal(status) == isRefusal,
        "isRefusal disagrees with the fixture case \(name)")
      #expect(
        (WhelkHubAdapter.retryBearer(status: 401, token: lease, member: member) != nil)
          == hasOther,
        "hasOtherCredential disagrees with the fixture case \(name)")
    }
  }

  @Test func aMatchingHubIsAccepted() throws {
    let handshake = WhelkHubAdapter.Handshake(
      name: "whelk-hub",
      version: "0.2.0",
      wireProtocol: UInt32(WhelkHubAdapter.expectedProtocol), devicePublicKey: nil
    )
    try WhelkHubAdapter.requireCompatible(handshake, address: "hub.local:41235")
  }

  @Test func aHubBehindTheClientSaysToUpdateTheHub() throws {
    let handshake = WhelkHubAdapter.Handshake(
      name: "whelk-hub", version: "0.1.0",
      wireProtocol: UInt32(WhelkHubAdapter.expectedProtocol - 1),
      devicePublicKey: nil
    )
    let error = #expect(throws: AdapterError.self) {
      try WhelkHubAdapter.requireCompatible(handshake, address: "hub.local:41235")
    }
    #expect(
      try #require(error)
        == .protocolMismatch(
          address: "hub.local:41235", hub: WhelkHubAdapter.expectedProtocol - 1,
          client: WhelkHubAdapter.expectedProtocol))
  }

  @Test func aHubAheadOfTheClientSaysToUpdateTheApp() throws {
    let handshake = WhelkHubAdapter.Handshake(
      name: "whelk-hub", version: "9.9.9",
      wireProtocol: UInt32(WhelkHubAdapter.expectedProtocol + 1),
      devicePublicKey: nil
    )
    let error = #expect(throws: AdapterError.self) {
      try WhelkHubAdapter.requireCompatible(handshake, address: "hub.local:41235")
    }
    #expect(
      try #require(error)
        == .protocolMismatch(
          address: "hub.local:41235", hub: WhelkHubAdapter.expectedProtocol + 1,
          client: WhelkHubAdapter.expectedProtocol))
  }

  @Test func aHubWithNoProtocolFieldIsRefused() throws {
    let handshake = WhelkHubAdapter.Handshake(
      name: "whelk-hub", version: "0.0.1", wireProtocol: nil,
      devicePublicKey: nil
    )
    let error = #expect(throws: AdapterError.self) {
      try WhelkHubAdapter.requireCompatible(handshake, address: "hub.local:41235")
    }
    #expect(
      try #require(error)
        == .protocolMismatch(
          address: "hub.local:41235", hub: nil, client: WhelkHubAdapter.expectedProtocol))
  }

  @Test func theHandshakeDecodesTheHubsOwnJSON() throws {
    let json = #"{"name":"whelk-hub","version":"0.2.0","protocol":1}"#
    let decoded = hubHandshake(status: 200, body: json)
    #expect(decoded.name == "whelk-hub")
    #expect(decoded.version == "0.2.0")
    #expect(decoded.wireProtocol == 1)
  }

  @Test func aQuotedProtocolNumberIsStillRead() throws {
    let json = #"{"name":"whelk-hub","version":"0.2.0","protocol":"1"}"#
    let decoded = hubHandshake(status: 200, body: json)
    #expect(decoded.wireProtocol == 1)
  }

  @Test func aProtocolThatIsNeitherNumberNorNumericStringRefusesByVersion() throws {
    let json = #"{"name":"whelk-hub","version":"0.2.0","protocol":"banana"}"#
    let decoded = hubHandshake(status: 200, body: json)
    #expect(decoded.wireProtocol == nil)
    let error = #expect(throws: AdapterError.self) {
      try WhelkHubAdapter.requireCompatible(decoded, address: "hub.local:41235")
    }
    #expect(
      try #require(error)
        == .protocolMismatch(
          address: "hub.local:41235", hub: nil, client: WhelkHubAdapter.expectedProtocol))
  }

  @Test func aHandshakeMissingItsVersionStillRefusesUsefully() throws {
    let json = #"{"name":"whelk-hub"}"#
    let decoded = hubHandshake(status: 200, body: json)
    #expect(decoded.version == "")
    #expect(throws: AdapterError.self) {
      try WhelkHubAdapter.requireCompatible(decoded, address: "hub.local:41235")
    }
  }

  @Test func aNonObjectBodyRefusesByVersionRatherThanByDecodeError() async throws {
    StubURLProtocol.register(
      host: "d-html.local",
      pathResponses: [
        "/app": [.http(status: 200, body: Data("<html>captive portal</html>".utf8))],
        "/session": [.http(status: 200, body: Data(#"{"session_id":"ses_new"}"#.utf8))],
      ])
    let config = URLSessionConfiguration.ephemeral
    config.protocolClasses = [StubURLProtocol.self]
    let error = await #expect(throws: AdapterError.self) {
      _ = try await WhelkHubAdapter.createSession(
        baseURL: URL(string: "http://d-html.local:41235")!,
        workspace: "~/w", modelEndpoint: "http://hub:1234/v1", model: "m",
        token: "dev-token", urlSession: URLSession(configuration: config)
      )
    }
    #expect(
      try #require(error)
        == .protocolMismatch(
          address: "d-html.local:41235", hub: nil, client: WhelkHubAdapter.expectedProtocol))
    let paths = StubURLProtocol.recordedRequests(host: "d-html.local").map(\.path)
    #expect(!paths.contains("/session"))
  }

  @Test func a404OnTheHandshakeMeansTheHubPredatesIt() async throws {
    StubURLProtocol.register(
      host: "d-oldroute.local",
      pathResponses: [
        "/app": [.http(status: 404, body: Data(#"{"error":"not found"}"#.utf8))],
        "/session": [.http(status: 200, body: Data(#"{"session_id":"ses_new"}"#.utf8))],
      ])
    let config = URLSessionConfiguration.ephemeral
    config.protocolClasses = [StubURLProtocol.self]
    let error = await #expect(throws: AdapterError.self) {
      _ = try await WhelkHubAdapter.createSession(
        baseURL: URL(string: "http://d-oldroute.local:41235")!,
        workspace: "~/w", modelEndpoint: "http://hub:1234/v1", model: "m",
        token: "dev-token", urlSession: URLSession(configuration: config)
      )
    }
    #expect(
      try #require(error)
        == .protocolMismatch(
          address: "d-oldroute.local:41235", hub: nil, client: WhelkHubAdapter.expectedProtocol))
    let paths = StubURLProtocol.recordedRequests(host: "d-oldroute.local").map(\.path)
    #expect(!paths.contains("/session"))
  }

  @Test func a401OnTheHandshakeDefersToTheMintRatherThanBlocking() async throws {
    StubURLProtocol.register(
      host: "d-401.local",
      pathResponses: [
        "/app": [.http(status: 401, body: Data("unauthorized".utf8))],
        "/session": [.http(status: 401, body: Data("unauthorized".utf8))],
      ])
    let config = URLSessionConfiguration.ephemeral
    config.protocolClasses = [StubURLProtocol.self]
    let error = await #expect(throws: AdapterError.self) {
      _ = try await WhelkHubAdapter.createSession(
        baseURL: URL(string: "http://d-401.local:41235")!,
        workspace: "~/w", modelEndpoint: "http://hub:1234/v1", model: "m",
        token: "wrong", urlSession: URLSession(configuration: config)
      )
    }
    let message = try #require(error).userMessage
    #expect(!message.contains("Update the server"))
    let paths = StubURLProtocol.recordedRequests(host: "d-401.local").map(\.path)
    #expect(paths.contains("/session"), "a member that /app refuses must not block the mint")
  }

  @Test func aValidLeaseMintsThroughAnAppRouteThatRefusesTheMember() async throws {
    StubURLProtocol.register(
      host: "d-leaseok.local",
      pathResponses: [
        "/app": [.http(status: 403, body: Data("seat".utf8))],
        "/session": [.http(status: 200, body: Data(#"{"session_id":"ses_lease"}"#.utf8))],
      ])
    let config = URLSessionConfiguration.ephemeral
    config.protocolClasses = [StubURLProtocol.self]
    let info = try await WhelkHubAdapter.createSession(
      baseURL: URL(string: "http://d-leaseok.local:41235")!,
      workspace: "~/w", modelEndpoint: "http://hub:1234/v1", model: "m",
      token: "lease", member: "stale-member", urlSession: URLSession(configuration: config)
    )
    #expect(info.sessionID == "ses_lease", "the lease mints even when /app refuses the member")
  }

  @Test func anOlderHandshakeWithoutTheFieldStillDecodes() throws {
    let json = #"{"name":"whelk-hub","version":"0.0.1"}"#
    let decoded = hubHandshake(status: 200, body: json)
    #expect(decoded.wireProtocol == nil)
  }

  @Test func verifyRefusesAHubWhoseWireThisBuildCannotRead() async throws {
    let ahead = WhelkHubAdapter.expectedProtocol + 1
    StubURLProtocol.register(
      host: "d-verify-ahead.local",
      pathResponses: [
        "/app": [
          .http(
            status: 200,
            body: Data(#"{"name":"whelk-hub","version":"9.9.9","protocol":\#(ahead)}"#.utf8))
        ]
      ])
    let config = URLSessionConfiguration.ephemeral
    config.protocolClasses = [StubURLProtocol.self]
    let error = await #expect(throws: AdapterError.self) {
      try await WhelkHubAdapter.verify(
        baseURL: URL(string: "http://d-verify-ahead.local:41235")!,
        token: "t", urlSession: URLSession(configuration: config)
      )
    }
    #expect(
      try #require(error)
        == .protocolMismatch(
          address: "d-verify-ahead.local:41235", hub: ahead,
          client: WhelkHubAdapter.expectedProtocol))
  }

  @Test func verifyReportsARefusedTokenAsAnAuthFailure() async throws {
    StubURLProtocol.register(
      host: "d-verify-401.local",
      pathResponses: [
        "/app": [.http(status: 401, body: Data("unauthorized".utf8))]
      ])
    let config = URLSessionConfiguration.ephemeral
    config.protocolClasses = [StubURLProtocol.self]
    let error = await #expect(throws: AdapterError.self) {
      try await WhelkHubAdapter.verify(
        baseURL: URL(string: "http://d-verify-401.local:41235")!,
        token: "wrong", urlSession: URLSession(configuration: config)
      )
    }
    guard case .http(status: 401, _) = try #require(error) else {
      Issue.record("a refused token must stay an HTTP 401, not a version refusal")
      return
    }
  }

  @Test func verifyReturnsTheHandshakeOnACompatibleHub() async throws {
    let current = WhelkHubAdapter.expectedProtocol
    StubURLProtocol.register(
      host: "d-verify-ok.local",
      pathResponses: [
        "/app": [
          .http(
            status: 200,
            body: Data(#"{"name":"whelk-hub","version":"0.2.0","protocol":\#(current)}"#.utf8))
        ]
      ])
    let config = URLSessionConfiguration.ephemeral
    config.protocolClasses = [StubURLProtocol.self]
    let handshake = try await WhelkHubAdapter.verify(
      baseURL: URL(string: "http://d-verify-ok.local:41235")!,
      token: "right", urlSession: URLSession(configuration: config)
    )
    #expect(handshake.name == "whelk-hub")
    #expect(handshake.version == "0.2.0")
  }

  @Test func verifyRefusesAHubThatPredatesTheHandshakeRoute() async throws {
    StubURLProtocol.register(
      host: "d-verify-old.local",
      pathResponses: [
        "/app": [.http(status: 404, body: Data())]
      ])
    let config = URLSessionConfiguration.ephemeral
    config.protocolClasses = [StubURLProtocol.self]
    await #expect(throws: AdapterError.self) {
      try await WhelkHubAdapter.verify(
        baseURL: URL(string: "http://d-verify-old.local:41235")!,
        token: "t", urlSession: URLSession(configuration: config)
      )
    }
  }

  @Test func aMintAnsweringWithoutASessionNamesThatFailure() async throws {
    StubURLProtocol.register(
      host: "d-nosession.local",
      pathResponses: [
        "/app": [
          .http(
            status: 200, body: Data(#"{"name":"whelk-hub","version":"0.2.0","protocol":1}"#.utf8))
        ],
        "/session": [.http(status: 200, body: Data(#"{"ok":true}"#.utf8))],
      ])
    let config = URLSessionConfiguration.ephemeral
    config.protocolClasses = [StubURLProtocol.self]
    let error = await #expect(throws: AdapterError.self) {
      _ = try await WhelkHubAdapter.createSession(
        baseURL: URL(string: "http://d-nosession.local:41235")!,
        workspace: "~/w", modelEndpoint: "http://hub:1234/v1", model: "m",
        token: "dev-token", urlSession: URLSession(configuration: config)
      )
    }
    let thrown = try #require(error)
    #expect(thrown == .agentAnsweredWithoutSession)
  }
}
