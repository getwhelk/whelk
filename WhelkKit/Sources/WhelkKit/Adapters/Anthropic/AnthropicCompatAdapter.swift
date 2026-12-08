import Foundation

public struct AnthropicCompatAdapter: InferenceAdapter {
  public var baseURL: URL
  public var apiKey: String?
  public var promptCaching: Bool
  var wire: any AnthropicChatWire
  var urlSession: WhelkURLSession
  var retryDelays: [Duration] = [.milliseconds(500), .seconds(2)]
  public var onTransportStatus: (@Sendable (TransportStatus) -> Void)?
  var connectivityWaitBound: Duration = .seconds(30)

  public init(
    baseURL: URL,
    apiKey: String? = nil,
    promptCaching: Bool = true,
    wire: any AnthropicChatWire,
    urlSession: URLSession? = nil
  ) {
    self.baseURL = baseURL
    self.apiKey = apiKey
    self.promptCaching = promptCaching
    self.wire = wire
    self.urlSession = WhelkURLSession(urlSession ?? OpenAICompatAdapter.sharedStreamingSession)
  }

  public func stream(_ request: ChatRequest) -> AsyncStream<SessionEvent> {
    AsyncStream { continuation in
      let task = Task {
        await run(request, into: continuation)
        continuation.finish()
      }
      continuation.onTermination = { _ in task.cancel() }
    }
  }

  private func run(
    _ request: ChatRequest, into continuation: AsyncStream<SessionEvent>.Continuation
  ) async {
    func yield(_ events: [SessionEvent]) {
      for event in events { continuation.yield(event) }
    }

    func makeDecoder() -> any ChatTurnDecoder {
      wire.decoder(assistantMessageID: request.assistantMessageID, requestedModel: request.model)
    }
    guard
      let urlRequest = wire.chatRequest(
        request, baseURL: baseURL, apiKey: apiKey, promptCaching: promptCaching)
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

    var buffer: [UInt8] = []
    buffer.reserveCapacity(4096)
    for try await byte in bytes {
      buffer.append(byte)
      if byte == 0x0A {
        yield(decoder.push(buffer))
        buffer.removeAll(keepingCapacity: true)
      }
      try Task.checkCancellation()
    }
    if !buffer.isEmpty {
      yield(decoder.push(buffer))
    }
    yield(decoder.endOfStream())
  }

  public func models() async throws -> [ModelInfo] {
    guard var request = wire.modelsRequest(baseURL: baseURL, apiKey: apiKey) else {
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
    return models
  }

  private func classified(_ failure: AdapterFailure) -> AdapterError {
    .classified(wire.error(for: failure, messageID: nil, attempts: 1))
  }
}
