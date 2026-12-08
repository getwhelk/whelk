import Foundation

public enum AdapterError: Error, Sendable, Equatable {
  case invalidBaseURL(String)
  case http(status: Int, serverMessage: String?)
  case network(URLError.Code, description: String)
  case notSpeakingSSE

  case frameTooLarge
  case connectivityTimeout(seconds: Int)

  case cleartextToPublicHost

  case ambiguousHostLiteral

  case agentUnreachable(address: String, seconds: Int, reason: UnreachableReason)

  case agentAnsweredWithoutSession

  case serverAnswerUnreadable

  public enum UnreachableReason: Sendable, Equatable {
    case refused
    case unknownHost
    case timedOut
    case noNetwork
  }

  case protocolMismatch(address: String, hub: Int?, client: Int)

  case serverRefused(said: String)

  case classified(SessionError)

  public var userMessage: String {
    sessionError(messageID: nil).displayMessage
  }

  public var messageReason: ErrorReason {
    sessionError(messageID: nil).messageKey ?? .unknown
  }

  public var messageArguments: [String: String] {
    sessionError(messageID: nil).messageArgs ?? [:]
  }

  public var errorCode: ErrorCode {
    sessionError(messageID: nil).code
  }

  var underlyingDescription: String {
    sessionError(messageID: nil).underlying ?? ""
  }

  public func sessionError(messageID: MessageID?) -> SessionError {
    if case .classified(var error) = self {
      error.messageID = messageID
      return error
    }
    var stored = SessionError.fromCore(
      clientFailureErrorJson(failure: clientFailure, messageId: messageID?.rawValue),
      messageID: messageID)
    stored.message = stored.displayMessage
    return stored
  }

  public static func serverSentence(in serverMessage: String?) -> String? {
    serverSentenceIn(body: serverMessage)
  }

  var clientFailure: ClientFailure {
    switch self {
    case .invalidBaseURL(let raw):
      .chat(failure: .invalidBaseUrl(raw: raw))
    case .http(let status, let serverMessage):
      .chat(
        failure: .http(
          status: UInt16(clamping: status), body: Data((serverMessage ?? "").utf8),
          retryAfter: nil, nowSeconds: 0))
    case .network(let code, let description):
      .chat(
        failure: .transport(
          kind: Self.transport(code), detail: "URLError \(code.rawValue): \(description)"))
    case .connectivityTimeout(let seconds):
      .chat(failure: .connectivityTimeout(seconds: UInt32(clamping: seconds)))
    case .notSpeakingSSE: .notSpeakingSse
    case .frameTooLarge: .frameTooLarge
    case .serverAnswerUnreadable: .serverAnswerUnreadable
    case .cleartextToPublicHost: .cleartextToPublicHost
    case .ambiguousHostLiteral: .ambiguousHostLiteral
    case .agentUnreachable(let address, let seconds, let reason):
      .agentUnreachable(
        address: address, seconds: UInt32(clamping: seconds), cause: Self.cause(reason))
    case .agentAnsweredWithoutSession: .agentAnsweredWithoutSession
    case .protocolMismatch(let address, let hub, let client):
      .protocolMismatch(
        address: address, hub: hub.map { UInt32(clamping: $0) }, client: UInt32(clamping: client))
    case .serverRefused(let said): .serverRefused(said: said)
    case .classified(let error):
      .chat(failure: .unclassified(detail: error.underlying ?? error.message))
    }
  }

  public init(_ failure: ClientFailure) {
    switch failure {
    case .chat(.invalidBaseUrl(let raw)): self = .invalidBaseURL(raw)
    case .chat(.http(let status, let body, _, _)):
      self = .http(status: Int(status), serverMessage: String(decoding: body, as: UTF8.self))
    case .serverRefused(let said): self = .serverRefused(said: said)
    case .protocolMismatch(let address, let hub, let client):
      self = .protocolMismatch(address: address, hub: hub.map(Int.init), client: Int(client))
    case .notSpeakingSse: self = .notSpeakingSSE
    case .frameTooLarge: self = .frameTooLarge
    case .serverAnswerUnreadable: self = .serverAnswerUnreadable
    case .cleartextToPublicHost: self = .cleartextToPublicHost
    case .ambiguousHostLiteral: self = .ambiguousHostLiteral
    case .agentAnsweredWithoutSession: self = .agentAnsweredWithoutSession
    case .agentUnreachable, .rateLimited, .chat:
      self = .classified(
        SessionError.fromCore(
          clientFailureErrorJson(failure: failure, messageId: nil), messageID: nil))
    }
  }

  private static func transport(_ code: URLError.Code) -> TransportFailure {
    switch code {
    case .timedOut: .timedOut
    case .networkConnectionLost: .connectionLost
    case .appTransportSecurityRequiresSecureConnection: .transportSecurity
    case .cannotConnectToHost: .cannotConnect
    case .cannotFindHost, .dnsLookupFailed: .unknownHost
    case .notConnectedToInternet: .offline
    default: .other
    }
  }

  private static func cause(_ reason: UnreachableReason) -> UnreachableCause {
    switch reason {
    case .refused: .refused
    case .unknownHost: .unknownHost
    case .timedOut: .timedOut
    case .noNetwork: .noNetwork
    }
  }
}

extension SessionError {
  static func fromCore(_ json: String, messageID: MessageID?) -> SessionError {
    guard let error = try? JSONDecoder().decode(SessionError.self, from: Data(json.utf8)) else {
      return .undecodable(
        underlying: "whelk-core failure failed to decode: \(json)", messageID: messageID)
    }
    return error
  }
}

func postExpectingSuccess(_ request: URLRequest, using session: WhelkURLSession) async throws {
  _ = try await postExpectingBody(request, using: session)
}

func postExpectingBody(_ request: URLRequest, using session: WhelkURLSession) async throws -> Data {
  let (data, response) = try await session.data(for: request)
  guard let http = response as? HTTPURLResponse else { return data }
  guard (200..<300).contains(http.statusCode) else {
    throw AdapterError.http(
      status: http.statusCode,
      serverMessage: String(data: data, encoding: .utf8)
    )
  }
  return data
}

extension URL {
  var hostPortDescription: String {
    let host = self.host() ?? absoluteString
    guard let port else { return host }
    return "\(host):\(port)"
  }
}

extension AdapterError {
  static func isUnreachable(_ error: URLError, _ waitDelegate: ConnectivityWaitDelegate) -> Bool {
    if error.code == .cancelled { return waitDelegate.didGiveUp }
    return unreachableCodes.contains(error.code)
  }

  static func unreachableReason(_ error: URLError) -> UnreachableReason {
    switch error.code {
    case .cannotConnectToHost: return .refused
    case .cannotFindHost, .dnsLookupFailed: return .unknownHost
    case .timedOut: return .timedOut
    default: return .noNetwork
    }
  }

  private static let unreachableCodes: Set<URLError.Code> = [
    .cannotConnectToHost,
    .cannotFindHost,
    .dnsLookupFailed,
    .timedOut,
    .networkConnectionLost,
    .notConnectedToInternet,
  ]
}
