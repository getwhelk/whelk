import Foundation
import WhelkCore

public struct OpenAICompatAdapter: InferenceAdapter {
  public var baseURL: URL
  public var apiKey: String?
  public var dialect: Dialect
  var wire: any OpenAIChatWire
  var urlSession: WhelkURLSession
  var retryDelays: [Duration] = [.milliseconds(500), .seconds(2)]
  public var onTransportStatus: (@Sendable (TransportStatus) -> Void)?
  public var onUpstreamAnswered: (@Sendable (UpstreamAnswer) -> Void)?
  public var conversationID: String?
  var connectivityWaitBound: Duration = ChatResumeCursor.queuedFor

  public init(
    baseURL: URL,
    apiKey: String? = nil,
    dialect: Dialect = .generic,
    wire: any OpenAIChatWire,
    urlSession: URLSession? = nil
  ) {
    self.baseURL = baseURL
    self.apiKey = apiKey
    self.dialect = dialect
    self.wire = wire
    self.urlSession = WhelkURLSession(urlSession ?? Self.sharedStreamingSession)
  }

  static let sharedStreamingSession = makeStreamingSession()

  static func makeStreamingSession() -> URLSession {
    let configuration = URLSessionConfiguration.ephemeral
    configuration.timeoutIntervalForRequest = 300
    configuration.waitsForConnectivity = true
    return URLSession(configuration: configuration)
  }

  public func stream(_ request: ChatRequest) -> AsyncStream<SessionEvent> {
    AsyncStream { continuation in
      let task = Task {
        await run(request, into: continuation)
        continuation.finish()
      }
      continuation.onTermination = { _ in
        task.cancel()
      }
    }
  }

  private func run(
    _ request: ChatRequest, into continuation: AsyncStream<SessionEvent>.Continuation
  ) async {
    func yield(_ events: [SessionEvent]) {
      for event in events {
        continuation.yield(event)
      }
    }

    func makeDecoder() -> any ChatTurnDecoder {
      wire.decoder(assistantMessageID: request.assistantMessageID, requestedModel: request.model)
    }
    guard
      let urlRequest = wire.chatRequest(
        request, baseURL: baseURL, apiKey: apiKey, dialect: dialect,
        conversationID: conversationID)
    else {
      yield(makeDecoder().fail(.invalidBaseURL(baseURL.absoluteString), attempts: 1))
      return
    }

    for attempt in 1...(retryDelays.count + 1) {
      let decoder = makeDecoder()
      do {
        try await streamTurn(urlRequest, decoder: decoder, yield: yield)
        return
      } catch let refusal as AdapterError {
        yield(decoder.refuse(refusal))
        return
      } catch {
        guard let failure = AdapterFailure(error) else {
          yield(decoder.cancel())
          return
        }
        let canRetry =
          attempt <= retryDelays.count
          && decoder.decodedChunks == 0
          && failure.isTransient(wire.isTransient)
        guard canRetry else {
          yield(decoder.fail(failure, attempts: attempt))
          return
        }
        do {
          try await Task.sleep(for: retryDelays[attempt - 1])
        } catch {
          yield(decoder.cancel())
          return
        }
      }
    }
  }

  private func streamTurn(
    _ urlRequest: URLRequest,
    decoder: any ChatTurnDecoder,
    yield: ([SessionEvent]) -> Void
  ) async throws {
    var onWaiting: (@Sendable () -> Void)?
    if let report = onTransportStatus {
      onWaiting = { report(.waitingForConnectivity) }
    }
    let waitDelegate = ConnectivityWaitDelegate(bound: connectivityWaitBound, onWaiting: onWaiting)
    let bytes: URLSession.AsyncBytes
    let response: URLResponse
    do {
      (bytes, response) = try await urlSession.bytes(for: urlRequest, delegate: waitDelegate)
    } catch let urlError as URLError where urlError.code == .cancelled && waitDelegate.didGiveUp {
      throw AdapterFailure.connectivityTimeout(
        seconds: Int(connectivityWaitBound.components.seconds))
    }
    waitDelegate.cancelCountdown()
    onTransportStatus?(.streaming)
    try await AdapterFailure.validate(response, bodyIfFailed: bytes)
    if let answer = UpstreamAnswer(response: response) {
      onUpstreamAnswered?(answer)
    }

    let turn = urlRequest.value(forHTTPHeaderField: ChatResumeCursor.turnHeader) ?? ""
    var cursor =
      ChatResumeCursor.offered(by: response, turn: turn) ? ChatResumeCursor(turn: turn) : nil
    var stream = bytes
    var buffer: [UInt8] = []
    buffer.reserveCapacity(4096)
    while true {
      var failure: (any Error)?
      do {
        for try await byte in stream {
          cursor?.received(1)
          buffer.append(byte)
          if byte == 0x0A {
            yield(decoder.push(buffer))
            buffer.removeAll(keepingCapacity: true)
          }
          try Task.checkCancellation()
        }
      } catch let error as URLError where error.code != .cancelled {
        failure = error
      }
      if failure == nil, decoder.isComplete { break }
      guard var resume = cursor else {
        if let failure { throw failure }
        break
      }
      guard let resumed = try await reconnect(&resume, endedCleanly: failure == nil) else {
        if let failure { throw failure }
        break
      }
      cursor = resume
      switch resumed {
      case .bytes(let more):
        stream = more
      case .gone:
        yield(decoder.push(buffer) + decoder.answerGone())
        return
      }
    }
    if !buffer.isEmpty {
      yield(decoder.push(buffer))
    }
    yield(decoder.endOfStream())
  }

  private enum Resumed {
    case bytes(URLSession.AsyncBytes)
    case gone
  }

  private func reconnect(_ cursor: inout ChatResumeCursor, endedCleanly: Bool) async throws
    -> Resumed?
  {
    var clean = endedCleanly
    while true {
      guard
        case .reconnect(let path, let attempt, let afterMillis) = cursor.dropped(
          endedCleanly: clean)
      else { return nil }
      onTransportStatus?(.reconnecting(attempt: attempt))
      try await Task.sleep(for: .milliseconds(afterMillis))
      guard
        let request = wire.resumeRequest(
          path: path, baseURL: baseURL, apiKey: apiKey, dialect: dialect)
      else { return nil }
      do {
        let (bytes, response) = try await urlSession.bytes(for: request)
        let status = (response as? HTTPURLResponse)?.statusCode ?? 0
        if status == 404 || status == 410 { return .gone }
        if (200..<300).contains(status) {
          onTransportStatus?(.streaming)
          return .bytes(bytes)
        }
      } catch let error as URLError where error.code != .cancelled {
      }
      clean = false
    }
  }

  public func models() async throws -> [ModelInfo] {
    guard var request = wire.modelsRequest(baseURL: baseURL, apiKey: apiKey, dialect: dialect)
    else {
      throw classified(.invalidBaseURL(baseURL.absoluteString))
    }
    request.timeoutInterval = 15
    let waitDelegate = ConnectivityWaitDelegate(bound: .seconds(10))
    let data: Data
    let response: URLResponse
    do {
      (data, response) = try await urlSession.data(for: request, delegate: waitDelegate)
    } catch let urlError as URLError where urlError.code == .cancelled && waitDelegate.didGiveUp {
      throw classified(.connectivityTimeout(seconds: 10))
    }
    waitDelegate.cancelCountdown()
    guard let http = response as? HTTPURLResponse else {
      throw AdapterError.notSpeakingSSE
    }
    guard (200..<300).contains(http.statusCode) else {
      throw classified(AdapterFailure(http, body: data))
    }
    guard let models = wire.models(from: data) else {
      throw AdapterError.serverAnswerUnreadable
    }
    guard endpointIsCloud(url: baseURL.absoluteString) else { return models }
    return models.map { model in
      var copy = model
      if copy.exposure == nil { copy.exposure = .cloud }
      return copy
    }
  }

  private func classified(_ failure: AdapterFailure) -> AdapterError {
    .classified(wire.error(for: failure, messageID: nil, attempts: 1))
  }
}
