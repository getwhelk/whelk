import Foundation
import Testing

@testable import WhelkKit

@Suite("Hub watch link")
struct HubWatchTests {
  private func session() -> URLSession {
    let config = URLSessionConfiguration.ephemeral
    config.protocolClasses = [StubURLProtocol.self]
    return URLSession(configuration: config)
  }

  private let summaryBody = Data(
    #"{"session_id":"ses_7","workspace":"~/code/whelk","model":"m","looping":false,"loop_remaining":0,"loop_total":0,"scheduled":false,"awaiting_you":false,"turns":3,"status":"working","shared":true}"#
      .utf8)

  private let revokedBody = Data(
    #"{"error":"no session is shared under this link. The owner may have stopped sharing it."}"#
      .utf8)

  @Test func theOwnerSharesASessionAndGetsTheShareToken() async throws {
    let host = "w-share.local"
    StubURLProtocol.register(
      host: host,
      pathResponses: [
        "/session/ses_7/share": [.http(status: 200, body: Data(#"{"share":"shr_abc123"}"#.utf8))]
      ])
    let adapter = WhelkHubAdapter(
      baseURL: URL(string: "http://\(host):41235")!, sessionID: "ses_7", token: "lease",
      member: "member", urlSession: session())
    let share = try await adapter.share(sessionID: "ses_7")
    #expect(share == "shr_abc123")
  }

  @Test func theOwnerStopsSharing() async throws {
    let host = "w-unshare.local"
    StubURLProtocol.register(
      host: host,
      pathResponses: [
        "/session/ses_7/share": [.http(status: 200, body: Data(#"{"revoked":true}"#.utf8))]
      ])
    let adapter = WhelkHubAdapter(
      baseURL: URL(string: "http://\(host):41235")!, sessionID: "ses_7", token: "lease",
      urlSession: session())
    #expect(try await adapter.unshare(sessionID: "ses_7"))
  }

  @Test func theWatchSummaryNeverRetriesWithTheMemberToken() async throws {
    let host = "w-no-member.local"
    StubURLProtocol.register(
      host: host,
      pathResponses: ["/watch/shr_abc123": [.http(status: 403, body: Data())]])
    let adapter = WhelkHubAdapter(
      baseURL: URL(string: "http://\(host):41235")!, sessionID: "", token: "lease",
      member: "member", urlSession: session())
    await #expect(throws: AdapterError.self) {
      _ = try await adapter.watchSummary(share: "shr_abc123")
    }
    let seen = StubURLProtocol.recordedHeaders(host: host)
    #expect(seen.count == 1)
    #expect(seen.first?.headers["Authorization"] == "Bearer lease")
  }

  @Test func theFirstServerThatKnowsTheShareWins() async throws {
    let gone = "w-gone.local"
    let found = "w-found.local"
    StubURLProtocol.register(
      host: gone, pathResponses: ["/watch/shr_abc123": [.http(status: 404, body: revokedBody)]])
    StubURLProtocol.register(
      host: found, pathResponses: ["/watch/shr_abc123": [.http(status: 200, body: summaryBody)]])
    let resolved = await WhelkHubAdapter.resolveWatch(
      share: "shr_abc123",
      candidates: [
        (URL(string: "http://\(gone):41235")!, "gone-lease"),
        (URL(string: "http://\(found):41235")!, "found-lease"),
      ],
      urlSession: session())
    let watched = try #require(resolved)
    #expect(watched.summary.sessionId == "ses_7")
    #expect(watched.summary.shared)
    #expect(watched.adapter.baseURL.host() == found)
    #expect(
      StubURLProtocol.recordedHeaders(host: found).first?.headers["Authorization"]
        == "Bearer found-lease")
  }

  @Test func noServerKnowsTheShare() async {
    let host = "w-none.local"
    StubURLProtocol.register(
      host: host, pathResponses: ["/watch/shr_abc123": [.http(status: 404, body: revokedBody)]])
    let resolved = await WhelkHubAdapter.resolveWatch(
      share: "shr_abc123", candidates: [(URL(string: "http://\(host):41235")!, "lease")],
      urlSession: session())
    #expect(resolved == nil)
  }

  @Test func theWatchTailReadsFramesAndTouchesNothingElse() async throws {
    let host = "w-tail.local"
    let frame = #"{"type":"done"}"#
    StubURLProtocol.register(
      host: host,
      pathResponses: [
        "/watch/shr_abc123/events": [
          .http(status: 200, body: Data("id: 4\ndata: \(frame)\n\n".utf8))
        ]
      ])
    let adapter = WhelkHubAdapter(
      baseURL: URL(string: "http://\(host):41235")!, sessionID: "ses_7", token: "lease",
      member: "member", urlSession: session())
    var received: [WhelkHubAdapter.Received] = []
    for try await item in adapter.watchEvents(share: "shr_abc123", since: 2) {
      received.append(item)
    }
    #expect(received.map(\.seq) == [4])
    let urls = StubURLProtocol.recordedURLs(host: host)
    #expect(urls.count == 1)
    #expect(urls.first?.contains("/watch/shr_abc123/events?since=2") == true)
  }

  @Test func aRevokedTailIsNamedAsRevoked() async {
    let host = "w-tail-revoked.local"
    StubURLProtocol.register(
      host: host,
      pathResponses: ["/watch/shr_abc123/events": [.http(status: 404, body: revokedBody)]])
    let adapter = WhelkHubAdapter(
      baseURL: URL(string: "http://\(host):41235")!, sessionID: "ses_7", token: "lease",
      urlSession: session())
    var caught: (any Error)?
    do {
      for try await _ in adapter.watchEvents(share: "shr_abc123") {}
    } catch {
      caught = error
    }
    #expect(caught.map(WhelkHubAdapter.shareRevoked) == true)
    #expect(!WhelkHubAdapter.shareRevoked(AdapterError.http(status: 500, serverMessage: nil)))
  }
}
