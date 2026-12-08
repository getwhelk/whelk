import Foundation

public enum TransportKind: Sendable, Equatable {
  case timedOut
  case connectionLost
  case cannotConnect
  case unknownHost
  case offline
  case transportSecurity
  case other

  init(_ code: URLError.Code) {
    switch code {
    case .timedOut: self = .timedOut
    case .networkConnectionLost: self = .connectionLost
    case .cannotConnectToHost: self = .cannotConnect
    case .cannotFindHost, .dnsLookupFailed: self = .unknownHost
    case .notConnectedToInternet: self = .offline
    case .appTransportSecurityRequiresSecureConnection: self = .transportSecurity
    default: self = .other
    }
  }
}

public enum AdapterFailure: Error, Sendable, Equatable {
  case invalidBaseURL(String)
  case http(status: Int, body: Data, retryAfter: String?)
  case transport(TransportKind, detail: String)
  case connectivityTimeout(seconds: Int)
  case unclassified(String)
}

public protocol ChatTurnDecoder: AnyObject {
  func push(_ bytes: [UInt8]) -> [SessionEvent]
  func endOfStream() -> [SessionEvent]
  func answerGone() -> [SessionEvent]
  func fail(_ failure: AdapterFailure, attempts: Int) -> [SessionEvent]
  func refuse(_ refusal: AdapterError) -> [SessionEvent]
  func cancel() -> [SessionEvent]

  var decodedChunks: Int { get }
  var isComplete: Bool { get }
}

public protocol OpenAIChatWire: Sendable {
  func chatRequest(
    _ request: ChatRequest, baseURL: URL, apiKey: String?, dialect: Dialect,
    conversationID: String?
  ) -> URLRequest?
  func modelsRequest(baseURL: URL, apiKey: String?, dialect: Dialect) -> URLRequest?
  func resumeRequest(path: String, baseURL: URL, apiKey: String?, dialect: Dialect)
    -> URLRequest?
  func models(from body: Data) -> [ModelInfo]?
  func decoder(assistantMessageID: MessageID, requestedModel: String) -> any ChatTurnDecoder
  func error(for failure: AdapterFailure, messageID: MessageID?, attempts: Int) -> SessionError
  func isTransient(_ kind: TransportKind) -> Bool
}

public protocol AnthropicChatWire: Sendable {
  func chatRequest(_ request: ChatRequest, baseURL: URL, apiKey: String?, promptCaching: Bool)
    -> URLRequest?
  func modelsRequest(baseURL: URL, apiKey: String?) -> URLRequest?
  func models(from body: Data) -> [ModelInfo]?
  func decoder(assistantMessageID: MessageID, requestedModel: String) -> any ChatTurnDecoder
  func error(for failure: AdapterFailure, messageID: MessageID?, attempts: Int) -> SessionError
  func isTransient(_ kind: TransportKind) -> Bool
}

extension AdapterFailure {
  init?(_ error: any Error) {
    switch error {
    case is CancellationError:
      return nil
    case let urlError as URLError where urlError.code == .cancelled:
      return nil
    case let failure as AdapterFailure:
      self = failure
    case let urlError as URLError:
      self = .transport(
        TransportKind(urlError.code),
        detail: "URLError \(urlError.code.rawValue): \(urlError.localizedDescription)")
    default:
      self = .unclassified(String(describing: error))
    }
  }

  init(_ http: HTTPURLResponse, body: Data) {
    self = .http(
      status: http.statusCode, body: body,
      retryAfter: http.value(forHTTPHeaderField: "Retry-After"))
  }

  func isTransient(_ rule: (TransportKind) -> Bool) -> Bool {
    guard case .transport(let kind, _) = self else { return false }
    return rule(kind)
  }

  static func validate(_ response: URLResponse, bodyIfFailed bytes: URLSession.AsyncBytes)
    async throws
  {
    guard let http = response as? HTTPURLResponse else {
      throw AdapterFailure.unclassified("the answer was not an HTTP response")
    }
    guard !(200..<300).contains(http.statusCode) else {
      return
    }
    var body = Data()
    if http.statusCode != 429 {
      for try await byte in bytes {
        body.append(byte)
        if body.count >= 16_384 {
          break
        }
      }
    }
    throw AdapterFailure(http, body: body)
  }
}
