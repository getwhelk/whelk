import Foundation

@testable import WhelkKit

final class StubChatWire: OpenAIChatWire, AnthropicChatWire, @unchecked Sendable {
  private let lock = NSLock()
  private var made: [StubTurnDecoder] = []

  var decoders: [StubTurnDecoder] { lock.withLock { made } }

  func chatRequest(
    _ request: ChatRequest, baseURL: URL, apiKey: String?, dialect: Dialect,
    conversationID: String?
  ) -> URLRequest? {
    var urlRequest = URLRequest(url: baseURL.appending(path: "v1/chat/completions"))
    urlRequest.httpMethod = "POST"
    urlRequest.setValue(
      request.assistantMessageID.rawValue, forHTTPHeaderField: ChatResumeCursor.turnHeader)
    urlRequest.setValue(conversationID, forHTTPHeaderField: "X-Whelk-Conversation")
    return urlRequest
  }

  func modelsRequest(baseURL: URL, apiKey: String?, dialect: Dialect) -> URLRequest? {
    URLRequest(url: baseURL.appending(path: "v1/models"))
  }

  func chatRequest(_ request: ChatRequest, baseURL: URL, apiKey: String?, promptCaching: Bool)
    -> URLRequest?
  {
    var urlRequest = URLRequest(url: baseURL.appending(path: "v1/messages"))
    urlRequest.httpMethod = "POST"
    return urlRequest
  }

  func modelsRequest(baseURL: URL, apiKey: String?) -> URLRequest? {
    URLRequest(url: baseURL.appending(path: "v1/models"))
  }

  func resumeRequest(path: String, baseURL: URL, apiKey: String?, dialect: Dialect)
    -> URLRequest?
  {
    URL(string: "\(baseURL.absoluteString)/v1/\(path)").map { URLRequest(url: $0) }
  }

  func models(from body: Data) -> [ModelInfo]? { nil }

  func decoder(assistantMessageID: MessageID, requestedModel: String) -> any ChatTurnDecoder {
    let decoder = StubTurnDecoder()
    lock.withLock { made.append(decoder) }
    return decoder
  }

  func error(for failure: AdapterFailure, messageID: MessageID?, attempts: Int) -> SessionError {
    SessionError(code: .unknown, message: "\(failure)", messageID: messageID)
  }

  func isTransient(_ kind: TransportKind) -> Bool {
    kind == .cannotConnect || kind == .connectionLost
  }
}

final class StubTurnDecoder: ChatTurnDecoder, @unchecked Sendable {
  enum Ending: Equatable {
    case endOfStream
    case answerGone
    case failed(AdapterFailure, attempts: Int)
    case refused(AdapterError)
    case cancelled
  }

  private(set) var received = Data()
  private(set) var ending: Ending?
  private(set) var decodedChunks = 0
  private(set) var isComplete = false

  func push(_ bytes: [UInt8]) -> [SessionEvent] {
    received.append(contentsOf: bytes)
    let line = String(decoding: bytes, as: UTF8.self)
    if line.hasPrefix("data: [DONE]") {
      isComplete = true
    } else if line.hasPrefix("data: ") {
      decodedChunks += 1
    }
    return [.turnAccepted(TurnAccepted(model: nil))]
  }

  func endOfStream() -> [SessionEvent] { end(.endOfStream) }
  func answerGone() -> [SessionEvent] { end(.answerGone) }
  func fail(_ failure: AdapterFailure, attempts: Int) -> [SessionEvent] {
    end(.failed(failure, attempts: attempts))
  }
  func refuse(_ refusal: AdapterError) -> [SessionEvent] { end(.refused(refusal)) }
  func cancel() -> [SessionEvent] { end(.cancelled) }

  private func end(_ ending: Ending) -> [SessionEvent] {
    self.ending = ending
    return [.done(Done())]
  }
}
