import Foundation
import WhelkCore

public struct OpenCodeAdapter: AgentSession {
  public var baseURL: URL
  public var sessionID: String
  public var token: String?
  var urlSession: WhelkURLSession
  public var onSessionDiff: (@Sendable ([FileDiff]) -> Void)?

  public init(baseURL: URL, sessionID: String, token: String? = nil, urlSession: URLSession? = nil)
  {
    self.baseURL = baseURL
    self.sessionID = sessionID
    self.token = token
    self.urlSession = WhelkURLSession(urlSession ?? OpenAICompatAdapter.sharedStreamingSession)
  }

  public struct SessionInfo: Sendable {
    public var id: String
    public var directory: String?

    public init(id: String, directory: String? = nil) {
      self.id = id
      self.directory = directory
    }
  }

  public static let connectTimeout: TimeInterval = 10

  public static func createSession(
    baseURL: URL,
    token: String? = nil,
    urlSession: URLSession? = nil,
    timeout: TimeInterval = connectTimeout
  ) async throws -> SessionInfo {
    let request = opencodeCreateSessionCall(timeoutSeconds: UInt32(timeout)).urlRequest(
      baseURL: baseURL, bearer: token)
    let session = WhelkURLSession(urlSession ?? OpenAICompatAdapter.sharedStreamingSession)
    let waitDelegate = ConnectivityWaitDelegate(bound: .seconds(Int64(timeout)))
    let data: Data
    let response: URLResponse
    do {
      (data, response) = try await session.data(for: request, delegate: waitDelegate)
    } catch let urlError as URLError where AdapterError.isUnreachable(urlError, waitDelegate) {
      throw AdapterError.agentUnreachable(
        address: baseURL.hostPortDescription,
        seconds: Int(timeout),
        reason: AdapterError.unreachableReason(urlError)
      )
    }
    waitDelegate.cancelCountdown()
    guard let http = response as? HTTPURLResponse, (200..<300).contains(http.statusCode) else {
      let status = (response as? HTTPURLResponse)?.statusCode ?? -1
      throw AdapterError.http(status: status, serverMessage: String(data: data, encoding: .utf8))
    }
    guard let session = opencodeSession(body: String(decoding: data, as: UTF8.self)) else {
      throw AdapterError.agentAnsweredWithoutSession
    }
    return SessionInfo(id: session.id, directory: session.directory)
  }

  public func respond(to request: PermissionRequestID, selecting option: PermissionOptionID)
    async throws
  {
    let urlRequest = opencodePermissionCall(
      sessionId: sessionID, requestId: request.rawValue, optionId: option.rawValue
    ).urlRequest(baseURL: baseURL, bearer: token)
    try await postExpectingSuccess(urlRequest, using: urlSession)
  }

  public func fetchDiff() async throws -> [FileDiff] {
    let request = opencodeDiffCall(sessionId: sessionID).urlRequest(
      baseURL: baseURL, bearer: token)
    let (data, response) = try await urlSession.data(for: request)
    guard let http = response as? HTTPURLResponse, (200..<300).contains(http.statusCode) else {
      throw AdapterError.http(
        status: (response as? HTTPURLResponse)?.statusCode ?? -1,
        serverMessage: String(data: data, encoding: .utf8)
      )
    }
    guard let diffs = opencodeFileDiffs(body: String(decoding: data, as: UTF8.self)) else {
      throw AdapterError.serverAnswerUnreadable
    }
    return diffs
  }

  public func steer(_ text: String, model: String = "") -> (
    failures: FailureBox, task: Task<Void, Never>?
  ) {
    postMessage(text: text, model: model)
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
    var mapper = OpenCodeStreamMapper(sessionID: sessionID)
    mapper.onSessionDiff = onSessionDiff

    func yield(_ events: [SessionEvent]) {
      for event in events {
        continuation.yield(event)
      }
    }

    do {
      let eventRequest = opencodeEventsCall().urlRequest(baseURL: baseURL, bearer: token)
      let (bytes, eventResponse) = try await urlSession.bytes(for: eventRequest)
      guard let http = eventResponse as? HTTPURLResponse, (200..<300).contains(http.statusCode)
      else {
        throw AdapterError.http(
          status: (eventResponse as? HTTPURLResponse)?.statusCode ?? -1, serverMessage: nil
        )
      }

      let post = postPrompt(request)
      defer { post.task?.cancel() }
      let postFailure = post.failures

      let frames = SseFrameDecoder()
      for try await chunk in bytes.chunks() {
        for frame in frames.push(bytes: Data(chunk)) {
          yield(mapper.map(frame))
        }
        if frames.overflowed() { throw AdapterError.frameTooLarge }
        if mapper.sawIdle {
          break
        }
        if let failure = postFailure.value {
          throw failure
        }
        try Task.checkCancellation()
      }
      if let failure = postFailure.value, !mapper.sawIdle {
        throw failure
      }
      if !mapper.sawIdle {
        if !mapper.sawError {
          let dropped = AdapterError.network(
            .networkConnectionLost,
            description: "event bus ended before session.idle"
          )
          yield([.error(dropped.sessionError(messageID: mapper.errorMessageID))])
        }
        yield(mapper.finish(outcome: .failed))
      }
    } catch is CancellationError {
      fireAbort()
      yield(mapper.finish(outcome: .cancelled))
    } catch let urlError as URLError where urlError.code == .cancelled {
      fireAbort()
      yield(mapper.finish(outcome: .cancelled))
    } catch let adapterError as AdapterError {
      if !mapper.sawError {
        yield([.error(adapterError.sessionError(messageID: mapper.errorMessageID))])
      }
      yield(mapper.finish(outcome: .failed))
    } catch let urlError as URLError {
      if !mapper.sawError {
        let adapterError = AdapterError.network(
          urlError.code, description: urlError.localizedDescription)
        yield([.error(adapterError.sessionError(messageID: mapper.errorMessageID))])
      }
      yield(mapper.finish(outcome: .failed))
    } catch {
      if !mapper.sawError {
        yield([
          .error(
            SessionError(
              code: .unknown,
              message: SessionError.sentence(for: .agentFailedUnclassified),
              underlying: String(describing: error),
              messageID: mapper.errorMessageID,
              messageKey: .agentFailedUnclassified
            ))
        ])
      }
      yield(mapper.finish(outcome: .failed))
    }
  }

  static let promptPostTimeout: TimeInterval = 3600

  public final class FailureBox: @unchecked Sendable {
    private let lock = NSLock()
    private var stored: (any Error)?

    func store(_ error: any Error) {
      lock.withLock { if stored == nil { stored = error } }
    }

    public var value: (any Error)? {
      lock.withLock { stored }
    }
  }

  private func postPrompt(_ request: ChatRequest) -> (
    failures: FailureBox, task: Task<Void, Never>?
  ) {
    postMessage(text: request.messages.last?.content ?? "", model: request.model)
  }

  private func postMessage(text: String, model: String) -> (
    failures: FailureBox, task: Task<Void, Never>?
  ) {
    let urlRequest = opencodeMessageCall(
      sessionId: sessionID, text: text, model: model,
      timeoutSeconds: UInt32(Self.promptPostTimeout)
    ).urlRequest(baseURL: baseURL, bearer: token)
    let failures = FailureBox()
    let session = urlSession
    let task = Task {
      do {
        let (payload, response) = try await session.data(for: urlRequest)
        if let http = response as? HTTPURLResponse, !(200..<300).contains(http.statusCode) {
          failures.store(
            AdapterError.http(
              status: http.statusCode,
              serverMessage: String(data: payload, encoding: .utf8)
            ))
        }
      } catch {
        failures.store(error)
      }
    }
    return (failures, task)
  }

  private func fireAbort() {
    let session = urlSession
    let request = opencodeAbortCall(sessionId: sessionID).urlRequest(
      baseURL: baseURL, bearer: token)
    Task {
      _ = try? await session.data(for: request)
    }
  }
}
