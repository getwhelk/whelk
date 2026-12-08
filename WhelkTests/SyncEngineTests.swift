import Foundation
import Testing
import WhelkKit

@testable import Whelk

final class SyncStubProtocol: URLProtocol {
  nonisolated(unsafe) static var segments: [[String: Any]] = []
  nonisolated(unsafe) static var forcedStatus: Int?
  nonisolated(unsafe) static var links: [String: [String: String]] = [:]
  nonisolated(unsafe) static var linkCounter = 0
  nonisolated(unsafe) static var batchRoute = true
  nonisolated(unsafe) static var posts: [String] = []
  static let lock = NSLock()

  static func reset() {
    lock.withLock {
      segments = []
      forcedStatus = nil
      links = [:]
      linkCounter = 0
      batchRoute = true
      posts = []
    }
  }

  override class func canInit(with request: URLRequest) -> Bool {
    request.url?.host == "sync-engine.local"
  }

  override class func canonicalRequest(for request: URLRequest) -> URLRequest { request }

  override func startLoading() {
    guard let url = request.url else {
      client?.urlProtocol(self, didFailWithError: URLError(.badURL))
      return
    }
    let method = request.httpMethod ?? "GET"
    var status = 200
    var body: [String: Any] = [:]
    Self.lock.withLock {
      let parts = url.pathComponents.filter { $0 != "/" }
      if method == "POST" { Self.posts.append(url.lastPathComponent) }
      if let forced = Self.forcedStatus {
        status = forced
        body = ["error": "forced"]
      } else if method == "POST", parts == ["sync", "links"] {
        let id = "L\(Self.linkCounter)"
        Self.linkCounter += 1
        Self.links[id] = [:]
        status = 201
        body = ["link": id]
      } else if method == "PUT", parts.count == 4, parts[0] == "sync", parts[1] == "links" {
        let id = parts[2]
        let slot = parts[3]
        let posted =
          (try? JSONSerialization.jsonObject(with: requestBodyData())) as? [String: Any] ?? [:]
        if Self.links[id] != nil, let data = posted["data"] as? String {
          Self.links[id]?[slot] = data
          status = 202
        } else if Self.links[id] == nil {
          status = 404
          body = ["error": "gone"]
        }
      } else if method == "GET", parts.count == 4, parts[0] == "sync", parts[1] == "links" {
        let id = parts[2]
        let slot = parts[3]
        if let slots = Self.links[id] {
          if let value = slots[slot] {
            body = ["data": value]
          } else {
            body = ["data": NSNull()]
          }
        } else {
          status = 404
          body = ["error": "gone"]
        }
      } else if method == "POST", url.path.hasSuffix("/segments") {
        let posted =
          (try? JSONSerialization.jsonObject(with: requestBodyData())) as? [String: Any] ?? [:]
        let cursor = Self.segments.count
        var row = posted
        row["cursor"] = cursor
        Self.segments.append(row)
        status = 201
        body = ["cursor": cursor]
      } else if method == "POST", url.path.hasSuffix("/segments/batch") {
        let posted =
          (try? JSONSerialization.jsonObject(with: requestBodyData())) as? [String: Any] ?? [:]
        if Self.batchRoute, let rows = posted["segments"] as? [[String: Any]] {
          let first = Self.segments.count
          for (offset, row) in rows.enumerated() {
            var stored = row
            stored["cursor"] = first + offset
            Self.segments.append(stored)
          }
          status = 201
          body = ["cursors": Array(first..<Self.segments.count)]
        } else {
          status = 404
          body = ["error": "no such sync route"]
        }
      } else if method == "GET", url.path.hasSuffix("/segments") {
        let since =
          URLComponents(url: url, resolvingAgainstBaseURL: false)?
          .queryItems?.first { $0.name == "since" }?.value.flatMap(Int.init) ?? 0
        body = ["segments": Array(Self.segments.dropFirst(since)), "next": Self.segments.count]
      }
    }
    let data = (try? JSONSerialization.data(withJSONObject: body)) ?? Data()
    let response = HTTPURLResponse(
      url: url, statusCode: status, httpVersion: nil,
      headerFields: ["Content-Type": "application/json"])!
    client?.urlProtocol(self, didReceive: response, cacheStoragePolicy: .notAllowed)
    client?.urlProtocol(self, didLoad: data)
    client?.urlProtocolDidFinishLoading(self)
  }

  override func stopLoading() {}

  private func requestBodyData() -> Data {
    if let body = request.httpBody { return body }
    guard let stream = request.httpBodyStream else { return Data() }
    stream.open()
    defer { stream.close() }
    var data = Data()
    var buffer = [UInt8](repeating: 0, count: 4096)
    while stream.hasBytesAvailable {
      let read = stream.read(&buffer, maxLength: buffer.count)
      guard read > 0 else { break }
      data.append(buffer, count: read)
    }
    return data
  }
}

@Suite(.serialized)
struct SyncEngineTests {
  private let base = URL(string: "http://sync-engine.local:41235")!

  private func session() -> URLSession {
    let configuration = URLSessionConfiguration.ephemeral
    configuration.protocolClasses = [SyncStubProtocol.self]
    return URLSession(configuration: configuration)
  }

  @Test func pushThenPullRoundTripsPlaintextAndIds() async throws {
    SyncStubProtocol.reset()
    let key = Data(repeating: 7, count: 32)
    try await SyncEngine.push(
      baseURL: base, token: "tok", syncKey: key, conversation: "c1", device: "dev-a",
      events: [(1, Data("hello".utf8)), (2, Data("world".utf8))], urlSession: session())
    let page = try await SyncEngine.pull(
      baseURL: base, token: "tok", syncKey: key, since: 0, urlSession: session())
    #expect(page.next == 2)
    #expect(page.segments.count == 2)
    #expect(page.segments[0].conversation == "c1")
    #expect(page.segments[0].device == "dev-a")
    #expect(page.segments[0].plaintext == Data("hello".utf8))
    #expect(page.segments[1].plaintext == Data("world".utf8))
  }

  private func numbered(_ count: UInt64) -> [(seq: UInt64, plaintext: Data)] {
    (1...count).map { ($0, Data("event \($0)".utf8)) }
  }

  @Test func twelveHundredEventsGoUpInThreeRequests() async throws {
    SyncStubProtocol.reset()
    let key = Data(repeating: 4, count: 32)
    try await SyncEngine.push(
      baseURL: base, token: "tok", syncKey: key, conversation: "c1", device: "dev-a",
      events: numbered(1_200), urlSession: session())
    #expect(SyncStubProtocol.posts == ["batch", "batch", "batch"])
    let page = try await SyncEngine.pull(
      baseURL: base, token: "tok", syncKey: key, since: 0, urlSession: session())
    #expect(page.segments.count == 1_200)
    #expect(page.segments[0].plaintext == Data("event 1".utf8))
  }

  @Test func aServerWithoutTheBatchRouteGetsOnePostPerSegment() async throws {
    SyncStubProtocol.reset()
    SyncStubProtocol.batchRoute = false
    let key = Data(repeating: 4, count: 32)
    try await SyncEngine.push(
      baseURL: base, token: "tok", syncKey: key, conversation: "c1", device: "dev-a",
      events: numbered(3), urlSession: session())
    #expect(SyncStubProtocol.posts == ["batch", "segments", "segments", "segments"])
    let page = try await SyncEngine.pull(
      baseURL: base, token: "tok", syncKey: key, since: 0, urlSession: session())
    #expect(page.segments.map(\.seq) == [1, 2, 3])
    SyncStubProtocol.reset()
  }

  @Test func aKeyOfWrongLengthIsRejected() async {
    await #expect(throws: SyncEngine.EngineError.self) {
      try await SyncEngine.push(
        baseURL: base, token: nil, syncKey: Data(count: 3), conversation: "c1", device: "d",
        events: [(1, Data())], urlSession: session())
    }
  }

  @Test func aSegmentThatDoesNotOpenIsSkipped() async throws {
    SyncStubProtocol.reset()
    let key = Data(repeating: 1, count: 32)
    try await SyncEngine.push(
      baseURL: base, token: "tok", syncKey: key, conversation: "c1", device: "dev-a",
      events: [(1, Data("real".utf8))], urlSession: session())
    let space = try #require(syncSpaceId(syncKey: key))
    let route = try #require(syncRoute(syncKey: key, conversation: "c1", device: "dev-a"))
    _ = try await SyncClient.postSegment(
      baseURL: base, space: space, conversationTag: route.conversationTag,
      deviceTag: route.deviceTag, seq: 2, sealed: Data("not sealed".utf8), token: "tok",
      urlSession: session())
    let page = try await SyncEngine.pull(
      baseURL: base, token: "tok", syncKey: key, since: 0, urlSession: session())
    #expect(page.next == 2)
    #expect(page.segments.count == 1)
    #expect(page.segments[0].plaintext == Data("real".utf8))
  }

  @Test func aFreshKeyReadsEmpty() async throws {
    SyncStubProtocol.reset()
    let page = try await SyncEngine.pull(
      baseURL: base, token: "tok", syncKey: Data(repeating: 5, count: 32), since: 0,
      urlSession: session())
    #expect(page.segments.isEmpty)
    #expect(page.next == 0)
  }

  @Test func aTransportRefusalPropagates() async {
    SyncStubProtocol.reset()
    SyncStubProtocol.forcedStatus = 503
    await #expect(throws: AdapterError.self) {
      _ = try await SyncEngine.pull(
        baseURL: base, token: "tok", syncKey: Data(repeating: 7, count: 32), since: 0,
        urlSession: session())
    }
    SyncStubProtocol.reset()
  }
}
