import Foundation
import Testing

@testable import WhelkKit

@Suite("Adapter connection resilience")
struct AdapterResilienceTests {

  private static let successBody = Data(
    """
    data: {"choices":[{"index":0,"delta":{"role":"assistant","content":"Hello"},"finish_reason":null}]}

    data: [DONE]

    """.utf8)

  private static let partialChunk = Data(
    """
    data: {"choices":[{"index":0,"delta":{"role":"assistant","content":"partial"},"finish_reason":null}]}


    """.utf8)

  private let wire = StubChatWire()

  private func makeAdapter(host: String, responses: [StubURLProtocol.StubResponse])
    -> OpenAICompatAdapter
  {
    StubURLProtocol.register(host: host, responses: responses)
    let configuration = URLSessionConfiguration.ephemeral
    configuration.protocolClasses = [StubURLProtocol.self]
    var adapter = OpenAICompatAdapter(
      baseURL: URL(string: "http://\(host):1234")!,
      wire: wire,
      urlSession: URLSession(configuration: configuration)
    )
    adapter.retryDelays = [.zero, .zero]
    return adapter
  }

  private var chatRequest: ChatRequest {
    ChatRequest(model: "test-model", messages: [ChatMessage(role: .user, content: "hi")])
  }

  private func collect(_ adapter: OpenAICompatAdapter, releasingDropFor host: String? = nil)
    async -> [SessionEvent]
  {
    var events: [SessionEvent] = []
    for await event in adapter.stream(chatRequest) {
      events.append(event)
      if let host { StubURLProtocol.releaseDrop(host: host) }
    }
    return events
  }

  private var ending: StubTurnDecoder.Ending? { wire.decoders.last?.ending }

  @Test("a transient connect failure is retried invisibly, and the answer ends cleanly")
  func retriesTransientConnectFailure() async {
    let adapter = makeAdapter(
      host: "retry-recovers.local",
      responses: [
        .failure(.cannotConnectToHost),
        .failure(.networkConnectionLost),
        .http(status: 200, body: Self.successBody),
      ])

    _ = await collect(adapter)

    #expect(StubURLProtocol.requestCount(host: "retry-recovers.local") == 3)
    #expect(wire.decoders.map(\.ending) == [nil, nil, .endOfStream])
    #expect(wire.decoders.last?.received == Self.successBody)
  }

  @Test("gives up after three attempts and hands the core the transport failure")
  func givesUpAfterThreeAttempts() async {
    let adapter = makeAdapter(
      host: "retry-exhausted.local", responses: [.failure(.cannotConnectToHost)])

    let events = await collect(adapter)

    #expect(StubURLProtocol.requestCount(host: "retry-exhausted.local") == 3)
    guard case .failed(.transport(.cannotConnect, _), let attempts) = ending else {
      Issue.record("expected a transport failure, got \(String(describing: ending))")
      return
    }
    #expect(attempts == 3)
    #expect(events.last == .done(Done()))
  }

  @Test("no retry once the stream has started; the partial reply ends as a dropped connection")
  func neverRetriesAfterFirstChunk() async {
    let adapter = makeAdapter(
      host: "retry-midstream.local",
      responses: [
        .httpThenDrop(status: 200, partialBody: Self.partialChunk, failure: .networkConnectionLost),
        .http(status: 200, body: Self.successBody),
      ])
    StubURLProtocol.gateDrop(host: "retry-midstream.local")

    _ = await collect(adapter, releasingDropFor: "retry-midstream.local")

    #expect(!StubURLProtocol.dropGateExpired(host: "retry-midstream.local"))
    #expect(StubURLProtocol.requestCount(host: "retry-midstream.local") == 1)
    #expect(wire.decoders.count == 1)
    guard case .failed(.transport(.connectionLost, _), 1) = ending else {
      Issue.record("expected a dropped connection, got \(String(describing: ending))")
      return
    }
    #expect(wire.decoders.last?.received == Self.partialChunk)
  }

  @Test("HTTP errors are not retried, and the core gets the status and the body")
  func neverRetriesHTTPErrors() async {
    let adapter = makeAdapter(
      host: "retry-http.local", responses: [.http(status: 401, body: Data("no".utf8))])

    _ = await collect(adapter)

    #expect(StubURLProtocol.requestCount(host: "retry-http.local") == 1)
    #expect(
      ending == .failed(.http(status: 401, body: Data("no".utf8), retryAfter: nil), attempts: 1))
  }

  @Test("a failure that is not a URL error is handed over as unclassified")
  func unclassifiedFailureStoresAReason() async {
    let adapter = makeAdapter(
      host: "unclassified-failure.local",
      responses: [.unclassifiedFailure(domain: "app.whelk.test", code: 7)])

    _ = await collect(adapter)

    guard case .failed(.unclassified, 1) = ending else {
      Issue.record("expected an unclassified failure, got \(String(describing: ending))")
      return
    }
  }

  @Test("a send the cleartext guard refuses ends with that refusal, not a retry")
  func cleartextRefusalEndsTheTurn() async {
    let adapter = OpenAICompatAdapter(baseURL: URL(string: "http://example.com:1234")!, wire: wire)

    _ = await collect(adapter)

    #expect(wire.decoders.count == 1)
    #expect(ending == .refused(.cleartextToPublicHost))
  }

  @Test("the conversation rides to the wire when the adapter knows it")
  func conversationReachesTheWire() async {
    var adapter = makeAdapter(
      host: "conversation.local", responses: [.http(status: 200, body: Self.successBody)])
    adapter.conversationID = "conv-1"

    _ = await collect(adapter)

    let headers = StubURLProtocol.recordedHeaders(host: "conversation.local").first?.headers
    #expect(headers?["X-Whelk-Conversation"] == "conv-1")
  }

  @Test("streaming session is patient: long first-token silences don't time out at 60s")
  func streamingSessionTimeouts() {
    let session = OpenAICompatAdapter.makeStreamingSession()
    #expect(session.configuration.timeoutIntervalForRequest == 300)
  }

  @Test("models request stays snappy for test-connection UX")
  func modelsRequestTimeout() async {
    let adapter = makeAdapter(
      host: "models-timeout.local", responses: [.http(status: 200, body: Data("{}".utf8))])

    _ = try? await adapter.models()

    #expect(StubURLProtocol.recordedRequests(host: "models-timeout.local").first?.timeout == 15)
  }
}

@Suite("A chat answer resumes after a drop")
struct ChatResumeTests {
  private let turn = MessageID(rawValue: "a-resume-1")
  private let wire = StubChatWire()

  private static let head = Data(
    """
    data: {"choices":[{"delta":{"content":"kept before, "}}]}

    data: {"cho
    """.utf8)

  private func adapter(host: String, rest: StubURLProtocol.StubResponse) -> OpenAICompatAdapter {
    StubURLProtocol.register(
      host: host,
      pathResponses: [
        "/v1/chat/completions": [
          .httpThenDrop(status: 200, partialBody: Self.head, failure: .networkConnectionLost)
        ],
        "/v1/chat/turns/\(turn.rawValue)": [rest],
      ])
    StubURLProtocol.addHeaders(host: host, [ChatResumeCursor.resumableHeader: "1"])
    StubURLProtocol.gateDrop(host: host)
    let configuration = URLSessionConfiguration.ephemeral
    configuration.protocolClasses = [StubURLProtocol.self]
    return OpenAICompatAdapter(
      baseURL: URL(string: "http://\(host):1234")!,
      wire: wire,
      urlSession: URLSession(configuration: configuration)
    )
  }

  private func run(_ adapter: OpenAICompatAdapter, host: String) async {
    let request = ChatRequest(
      model: "m", messages: [ChatMessage(role: .user, content: "hi")], assistantMessageID: turn)
    for await _ in adapter.stream(request) {
      StubURLProtocol.releaseDrop(host: host)
    }
    #expect(!StubURLProtocol.dropGateExpired(host: host))
  }

  @Test("a stream cut mid-reply resumes from its byte offset and keeps the whole answer")
  func keepsTheWholeAnswer() async throws {
    let host = "resume-whole.local"
    let rest = Data(
      """
      ices":[{"delta":{"content":"and after."},"finish_reason":"stop"}]}

      data: [DONE]


      """.utf8)
    await run(adapter(host: host, rest: .http(status: 200, body: rest)), host: host)

    let urls = StubURLProtocol.recordedURLs(host: host)
    #expect(urls.count == 2)
    #expect(
      urls.last?.hasSuffix("/v1/chat/turns/a-resume-1?since=\(Self.head.count)") == true, "\(urls)")
    #expect(
      StubURLProtocol.recordedHeaders(host: host).first?.headers[ChatResumeCursor.turnHeader]
        == "a-resume-1")
    #expect(wire.decoders.count == 1)
    #expect(wire.decoders.last?.received == Self.head + rest)
    #expect(wire.decoders.last?.ending == .endOfStream)
  }

  @Test("an answer the server no longer holds ends as gone and keeps what arrived")
  func goneIsNamed() async throws {
    let host = "resume-gone.local"
    await run(adapter(host: host, rest: .http(status: 410, body: Data())), host: host)
    #expect(wire.decoders.last?.received == Self.head)
    #expect(wire.decoders.last?.ending == .answerGone)
  }
}

final class StubURLProtocol: URLProtocol {
  enum StubResponse {
    case failure(URLError.Code)
    case unclassifiedFailure(domain: String, code: Int)
    case http(status: Int, body: Data)
    case httpThenDrop(status: Int, partialBody: Data, failure: URLError.Code)
  }

  private struct Registry {
    var scenarios: [String: [StubResponse]] = [:]
    var pathScenarios: [String: [String: [StubResponse]]] = [:]
    var requestCounts: [String: Int] = [:]
    var dropGates: [String: DispatchSemaphore] = [:]
    var dropGateExpired: Set<String> = []
    var recordedRequests: [String: [(path: String, body: Data?, timeout: TimeInterval)]] = [:]
    var recordedHeaders: [String: [(path: String, headers: [String: String])]] = [:]
    var recordedURLs: [String: [String]] = [:]
    var holds: [String: Hold] = [:]
    var extraHeaders: [String: [String: String]] = [:]
  }

  private struct Hold {
    let path: String
    let until: String
    let gate = DispatchSemaphore(value: 0)
    var released = false
    var expired = false
  }

  private static let lock = NSLock()
  nonisolated(unsafe) private static var registry = Registry()

  static func register(host: String, responses: [StubResponse]) {
    lock.withLock {
      registry.scenarios[host] = responses
      registry.requestCounts[host] = 0
    }
  }

  static func register(host: String, pathResponses: [String: [StubResponse]]) {
    lock.withLock {
      registry.pathScenarios[host] = pathResponses
      registry.requestCounts[host] = 0
      registry.recordedRequests[host] = []
      registry.recordedHeaders[host] = []
      registry.recordedURLs[host] = []
      registry.holds[host] = nil
    }
  }

  static func holdBody(host: String, path: String, untilRequestTo until: String) {
    lock.withLock { registry.holds[host] = Hold(path: path, until: until) }
  }

  static func holdExpired(host: String) -> Bool {
    lock.withLock { registry.holds[host]?.expired ?? false }
  }

  static func addHeaders(host: String, _ headers: [String: String]) {
    lock.withLock { registry.extraHeaders[host] = headers }
  }

  static func requestCount(host: String) -> Int {
    lock.withLock { registry.requestCounts[host] ?? 0 }
  }

  static func gateDrop(host: String) {
    lock.withLock {
      registry.dropGates[host] = DispatchSemaphore(value: 0)
      registry.dropGateExpired.remove(host)
    }
  }

  static func releaseDrop(host: String) {
    let gate = lock.withLock { registry.dropGates[host] }
    gate?.signal()
  }

  static func dropGateExpired(host: String) -> Bool {
    lock.withLock { registry.dropGateExpired.contains(host) }
  }

  static func recordedRequests(host: String) -> [(path: String, body: Data?, timeout: TimeInterval)]
  {
    lock.withLock { registry.recordedRequests[host] ?? [] }
  }

  static func recordedHeaders(host: String) -> [(path: String, headers: [String: String])] {
    lock.withLock { registry.recordedHeaders[host] ?? [] }
  }

  static func recordedURLs(host: String) -> [String] {
    lock.withLock { registry.recordedURLs[host] ?? [] }
  }

  override class func canInit(with request: URLRequest) -> Bool {
    guard let host = request.url?.host() else { return false }
    return lock.withLock {
      registry.scenarios[host] != nil || registry.pathScenarios[host] != nil
    }
  }

  override class func canonicalRequest(for request: URLRequest) -> URLRequest {
    request
  }

  override func startLoading() {
    guard let url = request.url, let host = url.host() else {
      client?.urlProtocol(self, didFailWithError: URLError(.badURL))
      return
    }
    let body: Data? =
      request.httpBody
      ?? request.httpBodyStream.map { stream in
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
    let (response, held, release): (StubResponse, DispatchSemaphore?, DispatchSemaphore?) =
      Self.lock.withLock {
        let count = Self.registry.requestCounts[host, default: 0]
        Self.registry.requestCounts[host] = count + 1
        Self.registry.recordedRequests[host, default: []].append(
          (url.path(), body, request.timeoutInterval))
        Self.registry.recordedHeaders[host, default: []].append(
          (url.path(), request.allHTTPHeaderFields ?? [:]))
        Self.registry.recordedURLs[host, default: []].append(url.absoluteString)
        var held: DispatchSemaphore?
        var release: DispatchSemaphore?
        if var hold = Self.registry.holds[host] {
          if hold.until == url.path(), !hold.released {
            hold.released = true
            release = hold.gate
          } else if hold.path == url.path(), !hold.released {
            held = hold.gate
          }
          Self.registry.holds[host] = hold
        }
        let responses: [StubResponse]
        if let byPath = Self.registry.pathScenarios[host] {
          responses = byPath[url.path()] ?? [.failure(.badURL)]
        } else {
          responses = Self.registry.scenarios[host] ?? [.failure(.badURL)]
        }
        return (responses[min(count, responses.count - 1)], held, release)
      }
    release?.signal()

    switch response {
    case .failure(let code):
      client?.urlProtocol(self, didFailWithError: URLError(code))
    case .unclassifiedFailure(let domain, let code):
      client?.urlProtocol(self, didFailWithError: NSError(domain: domain, code: code))
    case .http(let status, let body):
      let http = HTTPURLResponse(
        url: url, statusCode: status, httpVersion: "HTTP/1.1",
        headerFields: ["Content-Type": "text/event-stream"].merging(
          Self.lock.withLock { Self.registry.extraHeaders[host] ?? [:] }, uniquingKeysWith: { $1 })
      )!
      client?.urlProtocol(self, didReceive: http, cacheStoragePolicy: .notAllowed)
      guard let held else {
        client?.urlProtocol(self, didLoad: body)
        client?.urlProtocolDidFinishLoading(self)
        return
      }
      let loadingLoop = CFRunLoopGetCurrent()
      let client = client
      DispatchQueue.global().async {
        if held.wait(timeout: .now() + 30) == .timedOut {
          Self.lock.withLock { Self.registry.holds[host]?.expired = true }
        }
        held.signal()
        CFRunLoopPerformBlock(loadingLoop, CFRunLoopMode.commonModes.rawValue) {
          client?.urlProtocol(self, didLoad: body)
          client?.urlProtocolDidFinishLoading(self)
        }
        CFRunLoopWakeUp(loadingLoop)
      }
    case .httpThenDrop(let status, let partialBody, let failure):
      let http = HTTPURLResponse(
        url: url, statusCode: status, httpVersion: "HTTP/1.1",
        headerFields: ["Content-Type": "text/event-stream"].merging(
          Self.lock.withLock { Self.registry.extraHeaders[host] ?? [:] }, uniquingKeysWith: { $1 })
      )!
      client?.urlProtocol(self, didReceive: http, cacheStoragePolicy: .notAllowed)
      client?.urlProtocol(self, didLoad: partialBody)
      if let gate = Self.lock.withLock({ Self.registry.dropGates[host] }) {
        if gate.wait(timeout: .now() + 10) == .timedOut {
          Self.lock.withLock { Self.registry.dropGateExpired.insert(host) }
        }
      } else {
        Thread.sleep(forTimeInterval: 0.25)
      }
      client?.urlProtocol(self, didFailWithError: URLError(failure))
    }
  }

  override func stopLoading() {}
}
