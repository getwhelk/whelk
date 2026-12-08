import Foundation
import WhelkCore

/// Resolves the person's unit system for the `x-whelk-units` header: the stored
/// override, else the device measurement system. The US is the one locale that
/// defaults to imperial (WHK-1806). Returns nil when the value is "system", so
/// the server keeps its metric default.
enum WireUnits {
  static let settingKey = "unit_system"

  static func headerValue(defaults: UserDefaults = .standard) -> String? {
    let stored = defaults.string(forKey: settingKey)
    let choice = unitSystemFromWire(stored: stored)
    let deviceImperial = Locale.current.measurementSystem == .us
    let resolved = resolveUnitSystem(choice: choice, deviceImperial: deviceImperial)
    let wire = unitSystemWire(system: resolved)
    return wire == "system" ? nil : wire
  }
}

public struct RustChatWire: OpenAIChatWire {
  public init() {}

  public func chatRequest(
    _ request: ChatRequest, baseURL: URL, apiKey: String?, dialect: Dialect,
    conversationID: String?
  ) -> URLRequest? {
    let turn = ChatWireTurn(
      baseUrl: baseURL.absoluteString,
      apiKey: apiKey,
      dialect: dialect.rawValue,
      conversationId: conversationID,
      assistantMessageId: request.assistantMessageID.rawValue,
      model: request.model,
      systemPrompt: request.systemPrompt,
      messages: request.messages.map(Self.message),
      temperature: request.temperature,
      maxTokens: request.maxTokens.map(Int64.init),
      reasoningEffort: request.reasoningEffort
    )
    return openaiChatRequest(turn: turn).flatMap(Self.urlRequest)
  }

  public func modelsRequest(baseURL: URL, apiKey: String?, dialect: Dialect) -> URLRequest? {
    openaiModelsRequest(baseUrl: baseURL.absoluteString, apiKey: apiKey, dialect: dialect.rawValue)
      .flatMap(Self.urlRequest)
  }

  public func resumeRequest(path: String, baseURL: URL, apiKey: String?, dialect: Dialect)
    -> URLRequest?
  {
    openaiResumeRequest(
      baseUrl: baseURL.absoluteString, apiKey: apiKey, dialect: dialect.rawValue, path: path
    ).flatMap(Self.urlRequest)
  }

  public func models(from body: Data) -> [ModelInfo]? {
    openaiModelsFromBody(body: body)?.map {
      ModelInfo(
        id: $0.id, ownedBy: $0.ownedBy, exposure: $0.exposure.flatMap(ModelExposure.init),
        reasoning: $0.reasoning)
    }
  }

  public func decoder(assistantMessageID: MessageID, requestedModel: String) -> any ChatTurnDecoder
  {
    RustChatTurnDecoder(
      ChatStreamDecoder(
        assistantMessageId: assistantMessageID.rawValue, requestedModel: requestedModel))
  }

  public func error(for failure: AdapterFailure, messageID: MessageID?, attempts: Int)
    -> SessionError
  {
    Self.sessionError(
      chatFailureErrorJson(
        failure: Self.core(failure), messageId: messageID?.rawValue, attempts: UInt32(attempts)),
      messageID: messageID)
  }

  static func sessionError(_ json: String, messageID: MessageID?) -> SessionError {
    guard let error = try? JSONDecoder().decode(SessionError.self, from: Data(json.utf8)) else {
      return .undecodable(
        underlying: "whelk-core failure failed to decode: \(json)", messageID: messageID)
    }
    return error
  }

  public func isTransient(_ kind: TransportKind) -> Bool {
    transportFailureIsTransient(kind: Self.core(kind))
  }

  static func message(_ message: ChatMessage) -> ChatWireMessage {
    ChatWireMessage(
      role: message.role.rawValue,
      content: message.content,
      imageUrls: message.attachments.filter { $0.kind == .image }.map(\.dataURL)
    )
  }

  static func urlRequest(_ wire: WireRequest) -> URLRequest? {
    guard let url = URL(string: wire.url) else { return nil }
    var request = URLRequest(url: url)
    request.httpMethod = wire.method
    for header in wire.headers {
      request.setValue(header.value, forHTTPHeaderField: header.name)
    }
    let zone = TimeZone.current
    request.setValue(zone.identifier, forHTTPHeaderField: "x-whelk-timezone")
    request.setValue(
      String(zone.secondsFromGMT() / 60), forHTTPHeaderField: "x-whelk-tz-offset-min")
    if let units = WireUnits.headerValue() {
      request.setValue(units, forHTTPHeaderField: "x-whelk-units")
    }
    request.httpBody = wire.body.map { Data($0.utf8) }
    return request
  }

  static func core(_ failure: AdapterFailure) -> ChatFailure {
    switch failure {
    case .invalidBaseURL(let raw):
      .invalidBaseUrl(raw: raw)
    case .http(let status, let body, let retryAfter):
      .http(
        status: UInt16(clamping: status), body: body, retryAfter: retryAfter,
        nowSeconds: Int64(Date().timeIntervalSince1970))
    case .transport(let kind, let detail):
      .transport(kind: core(kind), detail: detail)
    case .connectivityTimeout(let seconds):
      .connectivityTimeout(seconds: UInt32(clamping: seconds))
    case .unclassified(let detail):
      .unclassified(detail: detail)
    }
  }

  static func core(_ kind: TransportKind) -> TransportFailure {
    switch kind {
    case .timedOut: .timedOut
    case .connectionLost: .connectionLost
    case .cannotConnect: .cannotConnect
    case .unknownHost: .unknownHost
    case .offline: .offline
    case .transportSecurity: .transportSecurity
    case .other: .other
    }
  }
}

public struct RustAnthropicWire: AnthropicChatWire {
  public init() {}

  public func chatRequest(
    _ request: ChatRequest, baseURL: URL, apiKey: String?, promptCaching: Bool
  )
    -> URLRequest?
  {
    let turn = AnthropicWireTurn(
      baseUrl: baseURL.absoluteString,
      apiKey: apiKey,
      promptCaching: promptCaching,
      model: request.model,
      systemPrompt: request.systemPrompt,
      messages: request.messages.map(Self.message),
      maxTokens: request.maxTokens.map(Int64.init),
      reasoningEffort: request.reasoningEffort
    )
    return anthropicChatRequest(turn: turn).flatMap(RustChatWire.urlRequest)
  }

  public func modelsRequest(baseURL: URL, apiKey: String?) -> URLRequest? {
    anthropicModelsRequest(baseUrl: baseURL.absoluteString, apiKey: apiKey)
      .flatMap(RustChatWire.urlRequest)
  }

  public func models(from body: Data) -> [ModelInfo]? {
    anthropicModelsFromBody(body: body)?.map {
      ModelInfo(id: $0.id, ownedBy: $0.ownedBy, reasoning: $0.reasoning)
    }
  }

  public func decoder(assistantMessageID: MessageID, requestedModel: String) -> any ChatTurnDecoder
  {
    RustChatTurnDecoder(
      AnthropicStreamDecoder(
        assistantMessageId: assistantMessageID.rawValue, requestedModel: requestedModel))
  }

  public func error(for failure: AdapterFailure, messageID: MessageID?, attempts: Int)
    -> SessionError
  {
    RustChatWire.sessionError(
      anthropicFailureErrorJson(
        failure: RustChatWire.core(failure), messageId: messageID?.rawValue,
        attempts: UInt32(attempts)),
      messageID: messageID)
  }

  public func isTransient(_ kind: TransportKind) -> Bool {
    RustChatWire().isTransient(kind)
  }

  static func message(_ message: ChatMessage) -> AnthropicWireMessage {
    AnthropicWireMessage(
      role: message.role.rawValue,
      content: message.content,
      images: message.attachments.filter { $0.kind == .image }.map {
        AnthropicImage(mediaType: $0.mimeType, base64: $0.base64)
      }
    )
  }
}

final class RustChatTurnDecoder: ChatTurnDecoder {
  private let core: any RustDecoderObject
  private let stream: RustStreamDecoder

  init(_ core: any RustDecoderObject) {
    self.core = core
    stream = RustStreamDecoder(core)
  }

  func push(_ bytes: [UInt8]) -> [SessionEvent] { stream.push(bytes) }
  func endOfStream() -> [SessionEvent] { stream.events(core.endOfStream()) }
  func answerGone() -> [SessionEvent] { stream.events(core.answerGone()) }
  func fail(_ failure: AdapterFailure, attempts: Int) -> [SessionEvent] {
    stream.events(core.fail(failure: RustChatWire.core(failure), attempts: UInt32(attempts)))
  }
  func refuse(_ refusal: AdapterError) -> [SessionEvent] {
    [.error(refusal.sessionError(messageID: stream.errorMessageID))] + stream.finishTurn(.failed)
  }
  func cancel() -> [SessionEvent] { stream.finishTurn(.cancelled) }
  var decodedChunks: Int { stream.decodedChunks }
  var isComplete: Bool { stream.sawDone || stream.sawFinishReason }
}
