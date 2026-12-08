import Foundation
import Testing

@testable import WhelkKit

@Suite("Cross-device sync transport")
struct SyncClientTests {
  private let space = String(repeating: "a", count: 64)
  private let conversationTag = String(repeating: "1", count: 64)
  private let deviceTag = String(repeating: "2", count: 64)

  private func session() -> URLSession {
    let configuration = URLSessionConfiguration.ephemeral
    configuration.protocolClasses = [StubURLProtocol.self]
    return URLSession(configuration: configuration)
  }

  private func baseURL(_ host: String) -> URL { URL(string: "http://\(host):41235")! }

  @Test(
    "a posted segment carries the opaque tags and base64 sealed bytes, and reads back the cursor")
  func postSegment() async throws {
    let host = "sync-post.local"
    StubURLProtocol.register(
      host: host,
      pathResponses: [
        "/sync/\(space)/segments": [.http(status: 201, body: Data(#"{"cursor":0}"#.utf8))]
      ])
    let sealed = Data([0xDE, 0xAD, 0xBE, 0xEF])
    let cursor = try await SyncClient.postSegment(
      baseURL: baseURL(host), space: space, conversationTag: conversationTag, deviceTag: deviceTag,
      seq: 1, sealed: sealed, token: "tok", urlSession: session())
    #expect(cursor == 0)

    let recorded = try #require(StubURLProtocol.recordedRequests(host: host).first)
    #expect(recorded.path == "/sync/\(space)/segments")
    let recordedBody = try #require(recorded.body)
    let body = try #require(
      try JSONSerialization.jsonObject(with: recordedBody) as? [String: Any])
    #expect(body["conversation"] as? String == conversationTag)
    #expect(body["device"] as? String == deviceTag)
    #expect(body["sealed"] as? String == sealed.base64EncodedString())
    #expect((body["conversation"] as? String) != "c1")
  }

  @Test("activity reads the active flag from GET /sync/activity")
  func activity() async throws {
    let host = "sync-activity.local"
    StubURLProtocol.register(
      host: host,
      pathResponses: [
        "/sync/activity": [.http(status: 200, body: Data(#"{"active":true}"#.utf8))]
      ])
    let active = try await SyncClient.activity(
      baseURL: baseURL(host), token: "tok", urlSession: session())
    #expect(active == true)
    let recorded = try #require(StubURLProtocol.recordedRequests(host: host).first)
    #expect(recorded.path == "/sync/activity")
    #expect(recorded.body == nil)
  }

  @Test("a segment page decodes its tags, seq and sealed bytes, and the next cursor")
  func listSegments() async throws {
    let host = "sync-list.local"
    let sealed = Data([1, 2, 3])
    let payload = """
      {"segments":[{"cursor":1,"conversation":"\(conversationTag)","device":"\(deviceTag)","seq":2,"sealed":"\(sealed.base64EncodedString())"}],"next":2}
      """
    StubURLProtocol.register(
      host: host,
      pathResponses: [
        "/sync/\(space)/segments": [.http(status: 200, body: Data(payload.utf8))]
      ])
    let page = try await SyncClient.listSegments(
      baseURL: baseURL(host), space: space, since: 1, token: "tok", urlSession: session())
    #expect(page.next == 2)
    #expect(page.segments.count == 1)
    #expect(page.segments[0].cursor == 1)
    #expect(page.segments[0].conversationTag == conversationTag)
    #expect(page.segments[0].seq == 2)
    #expect(page.segments[0].sealed == sealed)
  }

  @Test("a link is created, a slot is written as base64, and read back or nil")
  func linkSlots() async throws {
    let host = "sync-link.local"
    let written = Data([9, 8, 7])
    StubURLProtocol.register(
      host: host,
      pathResponses: [
        "/sync/links": [.http(status: 201, body: Data(#"{"link":"L1","expires_in":600}"#.utf8))],
        "/sync/links/L1/commitment": [
          .http(status: 202, body: Data("{}".utf8)),
          .http(status: 200, body: Data("{\"data\":\"\(written.base64EncodedString())\"}".utf8)),
        ],
        "/sync/links/L1/holder": [.http(status: 200, body: Data(#"{"data":null}"#.utf8))],
      ])
    let link = try await SyncClient.createLink(
      baseURL: baseURL(host), token: "tok", urlSession: session())
    #expect(link == "L1")

    try await SyncClient.putSlot(
      baseURL: baseURL(host), link: link, slot: "commitment", data: written, token: "tok",
      urlSession: session())
    let put = try #require(
      StubURLProtocol.recordedRequests(host: host).first { $0.path == "/sync/links/L1/commitment" })
    let putRawBody = try #require(put.body)
    let putBody = try #require(
      try JSONSerialization.jsonObject(with: putRawBody) as? [String: Any])
    #expect(putBody["data"] as? String == written.base64EncodedString())

    let read = try await SyncClient.getSlot(
      baseURL: baseURL(host), link: link, slot: "commitment", token: "tok", urlSession: session())
    #expect(read == written)

    let empty = try await SyncClient.getSlot(
      baseURL: baseURL(host), link: link, slot: "holder", token: "tok", urlSession: session())
    #expect(empty == nil)
  }

  @Test("a non-2xx status becomes an AdapterError")
  func refusal() async throws {
    let host = "sync-refusal.local"
    StubURLProtocol.register(
      host: host,
      pathResponses: [
        "/sync/\(space)/segments": [.http(status: 400, body: Data(#"{"error":"bad space"}"#.utf8))]
      ])
    await #expect(throws: AdapterError.self) {
      _ = try await SyncClient.listSegments(
        baseURL: baseURL(host), space: space, since: 0, token: "tok", urlSession: session())
    }
  }

  @Test("parseSlot tells an empty slot from an absent answer")
  func parseSlot() {
    #expect(syncSlot(body: #"{"data":null}"#) == .empty)
    #expect(syncSlot(body: #"{"data":"aGk="}"#) == .filled(data: Data("hi".utf8)))
    #expect(syncSlot(body: "{}") == .unreadable)
  }
}
